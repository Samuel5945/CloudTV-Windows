//! Cloud-drive integration (first slice: Quark).
//!
//! Session cookies are read from the same `cloud-session.json` as the C#
//! client and decrypted with Windows DPAPI (CurrentUser) using the shared
//! application entropy. The cookie never leaves the process.

use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::time::Duration;
use std::collections::VecDeque;

use anyhow::{Context, Result, anyhow};
use base64::Engine;
use serde_json::{Value, json};
use url::Url;

const QUARK_DRIVE_BASE: &str = "https://drive-pc.quark.cn/1/clouddrive/";
const QUARK_REFERER: &str = "https://pan.quark.cn/";
const QUARK_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/2.5.20 Chrome/100.0.4896.160 Electron/18.3.5.4-b478491100 Safari/537.36 Channel/pckk_other_ch";
const DPAPI_ENTROPY: &[u8] = b"CloudTV.CloudSession.v1";
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

#[derive(Clone, Debug)]
pub struct CloudSession {
    pub cookie: String,
    pub saved_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloudFile {
    pub fid: String,
    pub name: String,
    pub size: i64,
    pub is_folder: bool,
    /// Folder path for providers whose listing API is path-based (Baidu).
    pub path: String,
}

impl CloudFile {
    pub fn is_video(&self) -> bool {
        let lower = self.name.to_ascii_lowercase();
        [".mp4", ".mkv", ".avi", ".mov", ".m4v", ".webm", ".ts"]
            .iter()
            .any(|extension| lower.ends_with(extension))
    }

    pub fn size_text(&self) -> String {
        if self.is_folder {
            return "文件夹".to_string();
        }
        let bytes = self.size.max(0) as f64;
        if bytes >= 1024.0 * 1024.0 * 1024.0 {
            format!("{:.2} GB", bytes / (1024.0 * 1024.0 * 1024.0))
        } else if bytes >= 1024.0 * 1024.0 {
            format!("{:.0} MB", bytes / (1024.0 * 1024.0))
        } else {
            format!("{:.0} KB", bytes / 1024.0)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloudShare {
    pub provider: String,
    pub url: String,
    pub password: String,
    pub note: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloudShareFile {
    pub name: String,
    pub path: String,
    pub size: i64,
    pub fid: String,
    pub fid_token: String,
    pub parent_id: String,
}

impl CloudShareFile {
    pub fn size_text(&self) -> String {
        let bytes = self.size.max(0) as f64;
        if bytes >= 1024.0 * 1024.0 * 1024.0 {
            format!("{:.2} GB", bytes / (1024.0 * 1024.0 * 1024.0))
        } else if bytes >= 1024.0 * 1024.0 {
            format!("{:.0} MB", bytes / (1024.0 * 1024.0))
        } else {
            format!("{:.0} KB", bytes / 1024.0)
        }
    }
}

/// Reads the DPAPI-protected cloud session written by the C# client.
pub fn load_session(root: &Path, provider: &str) -> Option<CloudSession> {
    let path = root.join("cloud-session.json");
    let text = fs::read_to_string(path).ok()?;
    let document: Value = serde_json::from_str(&text).ok()?;
    let sessions = document.get("sessions")?.as_object()?;
    let (_, stored) = sessions
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(provider))?;
    let protected_cookie = stored.get("protectedCookie")?.as_str()?;
    let saved_at = stored
        .get("savedAt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let protected = base64::engine::general_purpose::STANDARD
        .decode(protected_cookie)
        .ok()?;
    let plain = unprotect_dpapi(&protected, DPAPI_ENTROPY).ok()?;
    let cookie = String::from_utf8(plain).ok()?;
    if cookie.trim().is_empty() {
        None
    } else {
        Some(CloudSession { cookie, saved_at })
    }
}

/// List files in the user's Quark drive folder. `"0"` is the root.
pub fn list_quark_folder(cookie: &str, parent_id: &str) -> Result<Vec<CloudFile>> {
    let client = quark_client()?;
    let url = format!(
        "{QUARK_DRIVE_BASE}file/sort?pdir_fid={}&_page=1&_size=200&pr=ucpro&fr=pc",
        urlencoding::encode(parent_id)
    );
    let response = client
        .get(&url)
        .header("Cookie", cookie)
        .header("Referer", QUARK_REFERER)
        .header("Accept", "application/json")
        .send()
        .context("请求夸克网盘文件列表")?;
    let status = response.status();
    let text = response.text().context("读取夸克网盘响应")?;
    if !status.is_success() {
        return Err(anyhow!(
            "夸克网盘 API 返回 HTTP {}：{}",
            status.as_u16(),
            shorten(&text)
        ));
    }
    let document: Value = serde_json::from_str(&text).context("夸克网盘返回了无效 JSON")?;
    ensure_quark_success(&document)?;
    let list = document
        .get("data")
        .and_then(|data| data.get("list"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut files: Vec<CloudFile> = list
        .iter()
        .filter_map(|item| {
            let fid = item.get("fid").and_then(Value::as_str)?.to_string();
            let name = item
                .get("file_name")
                .and_then(Value::as_str)
                .unwrap_or("（未命名）")
                .to_string();
            let size = value_i64(item.get("size")).unwrap_or(-1);
            let is_folder = item
                .get("dir")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(CloudFile {
                fid,
                name,
                size,
                is_folder,
                path: String::new(),
            })
        })
        .collect();
    files.sort_by(|left, right| {
        right
            .is_folder
            .cmp(&left.is_folder)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    Ok(files)
}

/// Ask Quark for a temporary download/playback URL of an own-drive file.
/// The returned URL must be requested with the same Cookie + Referer header.
pub fn quark_download_url(cookie: &str, fid: &str) -> Result<String> {
    let client = quark_client()?;
    let url = format!("{QUARK_DRIVE_BASE}file/download?pr=ucpro&fr=pc");
    let response = client
        .post(&url)
        .header("Cookie", cookie)
        .header("Referer", QUARK_REFERER)
        .header("Accept", "application/json")
        .json(&json!({ "fids": [fid] }))
        .send()
        .context("请求夸克下载地址")?;
    let status = response.status();
    let text = response.text().context("读取夸克下载地址响应")?;
    if !status.is_success() {
        return Err(anyhow!(
            "夸克网盘下载接口返回 HTTP {}：{}",
            status.as_u16(),
            shorten(&text)
        ));
    }
    let document: Value = serde_json::from_str(&text).context("夸克网盘返回了无效 JSON")?;
    ensure_quark_success(&document)?;
    // Quark returns `data` as an array of file entries for file/download
    // (the C# client's FirstString helper transparently unwraps the first
    // array element; this port must do the same).
    let data = document.get("data").ok_or_else(|| anyhow!("夸克下载接口缺少 data"))?;
    let entry = if data.is_array() { data.get(0) } else { Some(data) };
    entry
        .and_then(|entry| entry.get("download_url"))
        .and_then(Value::as_str)
        .filter(|url| !url.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("夸克网盘没有返回播放地址"))
}

/// Save a share file into `TVCloud/<shareId>/` (reusing an identical file
/// already there) and return a fresh download URL for playback. This mirrors
/// QuarkAccountService.PreparePlaybackAsync in the C# client.
pub fn prepare_quark_share_playback(
    cookie: &str,
    share: &CloudShare,
    file: &CloudShareFile,
) -> Result<String> {
    let share_id = quark_share_id(&share.url)?;
    let client = quark_client()?;
    let tvcloud = find_or_create_folder(&client, cookie, "0", "TVCloud")?;
    let destination = find_or_create_folder(&client, cookie, &tvcloud, &share_id)?;
    let target = match find_own_file(&client, cookie, &destination, &file.name, file.size)? {
        Some(existing) => existing,
        None => {
            let token = share_token(&client, cookie, &share_id, &share_password(share))?;
            let fresh_token = fresh_share_file_token(
                &client,
                cookie,
                &share_id,
                &token,
                &file.parent_id,
                &file.fid,
            )?
            .ok_or_else(|| anyhow!("夸克分享文件 token 已失效，请重新「查看文件」后再试。"))?;

            let save_url =
                "https://drive.quark.cn/1/clouddrive/share/sharepage/save?pr=ucpro&fr=pc";
            let save_body = json!({
                "fid_list": [file.fid],
                "fid_token_list": [fresh_token],
                "to_pdir_fid": destination,
                "pwd_id": share_id,
                "stoken": token,
                "pdir_fid": file.parent_id,
                "scene": "link",
            });
            let saved = quark_send(
                &client,
                reqwest::Method::POST,
                save_url,
                Some(cookie),
                Some(&save_body),
            )?;
            ensure_quark_success(&saved)?;
            let mut target = extract_saved_fid(&saved);
            if target.is_none() {
                if let Some(task_id) = saved
                    .get("data")
                    .and_then(|data| data.get("task_id"))
                    .and_then(Value::as_str)
                {
                    for retry in 0..18 {
                        std::thread::sleep(Duration::from_secs(1));
                        let task_url = format!(
                            "https://drive.quark.cn/1/clouddrive/share/task?task_id={}&retry_index={retry}&pr=ucpro&fr=pc",
                            urlencoding::encode(task_id)
                        );
                        if let Ok(task) = quark_send(
                            &client,
                            reqwest::Method::GET,
                            &task_url,
                            Some(cookie),
                            None,
                        ) {
                            target = extract_saved_fid(&task);
                            if target.is_some() {
                                break;
                            }
                        }
                    }
                }
            }
            if target.is_none() {
                std::thread::sleep(Duration::from_millis(800));
                target = find_own_file(&client, cookie, &destination, &file.name, file.size)?;
            }
            target.ok_or_else(|| {
                anyhow!("夸克网盘没有确认转存完成，请稍后在网盘 TVCloud 文件夹里查看。")
            })?
        }
    };

    quark_download_url(cookie, &target)
}

fn extract_saved_fid(document: &Value) -> Option<String> {
    let data = document.get("data")?;
    let save_as = data.get("save_as").unwrap_or(data);
    for key in ["save_as_top_fids", "save_as_top_fid"] {
        if let Some(value) = save_as.get(key) {
            if let Some(text) = value.as_str() {
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
            if let Some(first) = value.as_array().and_then(|items| items.first()) {
                if let Some(text) = first.as_str() {
                    return Some(text.to_string());
                }
            }
        }
    }
    None
}

fn quark_send(
    client: &reqwest::blocking::Client,
    method: reqwest::Method,
    url: &str,
    cookie: Option<&str>,
    body: Option<&Value>,
) -> Result<Value> {
    let mut request = client
        .request(method, url)
        .header("Referer", QUARK_REFERER)
        .header("Accept", "application/json");
    if let Some(cookie) = cookie {
        request = request.header("Cookie", cookie);
    }
    if let Some(body) = body {
        request = request.json(body);
    }
    let response = request.send().with_context(|| format!("请求夸克接口 {url}"))?;
    let status = response.status();
    let text = response.text().context("读取夸克接口响应")?;
    if !status.is_success() {
        return Err(anyhow!(
            "夸克网盘 API 返回 HTTP {}：{}",
            status.as_u16(),
            shorten(&text)
        ));
    }
    serde_json::from_str(&text).with_context(|| format!("夸克接口返回无效 JSON：{}", shorten(&text)))
}

fn find_or_create_folder(
    client: &reqwest::blocking::Client,
    cookie: &str,
    parent_id: &str,
    name: &str,
) -> Result<String> {
    for file in list_quark_folder(cookie, parent_id)? {
        if file.is_folder && file.name == name && !file.fid.is_empty() {
            return Ok(file.fid);
        }
    }
    let url = format!("{QUARK_DRIVE_BASE}file?pr=ucpro&fr=pc");
    let body = json!({
        "pdir_fid": parent_id,
        "file_name": name,
        "dir_path": "",
        "dir_init_lock": false,
    });
    let created = quark_send(client, reqwest::Method::POST, &url, Some(cookie), Some(&body))?;
    ensure_quark_success(&created)?;
    created
        .get("data")
        .and_then(|data| data.get("fid"))
        .and_then(Value::as_str)
        .filter(|fid| !fid.is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("夸克网盘没有返回新建文件夹的 ID。"))
}

fn find_own_file(
    client: &reqwest::blocking::Client,
    cookie: &str,
    parent_id: &str,
    file_name: &str,
    size: i64,
) -> Result<Option<String>> {
    for file in list_quark_folder(cookie, parent_id)? {
        if !file.is_folder
            && file.name == file_name
            && (size <= 0 || file.size < 0 || file.size == size)
        {
            return Ok(Some(file.fid));
        }
    }
    let _ = client;
    Ok(None)
}

fn share_token(
    client: &reqwest::blocking::Client,
    cookie: &str,
    share_id: &str,
    password: &str,
) -> Result<String> {
    let url = "https://drive.quark.cn/1/clouddrive/share/sharepage/token?pr=ucpro&fr=pc";
    let body = json!({ "pwd_id": share_id, "passcode": password });
    let document = quark_send(client, reqwest::Method::POST, url, Some(cookie), Some(&body))?;
    ensure_quark_success(&document)?;
    document
        .get("data")
        .and_then(|data| data.get("stoken"))
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("夸克网盘没有返回分享 token（分享可能已失效）。"))
}

fn fresh_share_file_token(
    client: &reqwest::blocking::Client,
    cookie: &str,
    share_id: &str,
    stoken: &str,
    parent_id: &str,
    wanted_fid: &str,
) -> Result<Option<String>> {
    for page in 1..=10 {
        let url = format!(
            "https://drive.quark.cn/1/clouddrive/share/sharepage/detail?pr=ucpro&fr=pc&pwd_id={}&stoken={}&pdir_fid={}&force=0&_page={page}&_size=100",
            urlencoding::encode(share_id),
            urlencoding::encode(stoken),
            urlencoding::encode(parent_id)
        );
        let document = quark_send(client, reqwest::Method::GET, &url, Some(cookie), None)?;
        let Some(list) = document
            .get("data")
            .and_then(|data| data.get("list"))
            .and_then(Value::as_array)
        else {
            return Ok(None);
        };
        let count = list.len();
        for item in list {
            if item.get("fid").and_then(Value::as_str) == Some(wanted_fid) {
                return Ok(item
                    .get("share_fid_token")
                    .and_then(Value::as_str)
                    .filter(|token| !token.is_empty())
                    .map(str::to_string));
            }
        }
        if count < 100 {
            return Ok(None);
        }
    }
    Ok(None)
}

/// HTTP headers mpv needs when opening a URL returned by Quark.
pub fn quark_player_headers(cookie: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Referer", QUARK_REFERER.to_string()),
        ("Cookie", cookie.to_string()),
    ]
}

const CLOUD_SHARE_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

/// Search public PanSou share links, filtered to Quark for this port.
/// (The C# client merges a bundled PanSou sidecar and the public web API;
/// the public API alone gives good Quark coverage without shipping an exe.)
pub fn search_quark_shares(keyword: &str) -> Result<Vec<CloudShare>> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return Err(anyhow!("没有可搜索的片名。"));
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(45))
        .user_agent(CLOUD_SHARE_USER_AGENT)
        .build()
        .context("创建云分享搜索客户端")?;
    let url = format!(
        "https://so.252035.xyz/api/search?kw={}&cloud_types=quark",
        urlencoding::encode(keyword)
    );
    let response = client
        .get(&url)
        .send()
        .context("请求 PanSou 云分享搜索")?
        .error_for_status()
        .context("PanSou 搜索 HTTP 错误")?;
    let text = response.text().context("读取 PanSou 响应")?;
    let document: Value = serde_json::from_str(&text).context("PanSou 返回了无效 JSON")?;
    let entries = document
        .get("data")
        .and_then(|data| data.get("merged_by_type"))
        .and_then(|merged| merged.get("quark"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut shares = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in entries {
        let Some(url) = entry.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !url.contains("pan.quark.cn/s/") || !seen.insert(url.to_string()) {
            continue;
        }
        shares.push(CloudShare {
            provider: "quark".to_string(),
            url: url.to_string(),
            password: entry
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            note: entry
                .get("note")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            source: entry
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
        });
        if shares.len() >= 8 {
            break;
        }
    }
    Ok(shares)
}

/// PanSou public API — Baidu share links. Transfer/listing needs the logged-in
/// Baidu cookie (see list_baidu_share_files / prepare_baidu_share_playback).
pub fn search_baidu_shares(keyword: &str) -> Result<Vec<CloudShare>> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return Err(anyhow!("没有可搜索的片名。"));
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(45))
        .user_agent(CLOUD_SHARE_USER_AGENT)
        .build()
        .context("创建百度云分享搜索客户端")?;
    let url = format!(
        "https://so.252035.xyz/api/search?kw={}&cloud_types=baidu",
        urlencoding::encode(keyword)
    );
    let text = client
        .get(&url)
        .send()
        .context("请求 PanSou 百度云分享搜索")?
        .error_for_status()
        .context("PanSou 百度搜索 HTTP 错误")?
        .text()
        .context("读取 PanSou 百度响应")?;
    let document: Value = serde_json::from_str(&text).context("PanSou 返回了无效 JSON")?;
    let entries = document
        .get("data")
        .and_then(|data| data.get("merged_by_type"))
        .and_then(|merged| merged.get("baidu"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut shares = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in entries {
        let Some(url) = entry.get("url").and_then(Value::as_str) else {
            continue;
        };
        let host_ok = url.contains("pan.baidu.com/s/") || url.contains("yun.baidu.com/s/");
        if !host_ok || !seen.insert(url.to_string()) {
            continue;
        }
        shares.push(CloudShare {
            provider: "baidu".to_string(),
            url: url.to_string(),
            password: entry
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            note: entry
                .get("note")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            source: entry
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
        });
        if shares.len() >= 6 {
            break;
        }
    }
    Ok(shares)
}

/// Resolve a public Quark share URL into its playable video files. Directories
/// are walked breadth-first (up to 14 API pages), without needing an account.
pub fn list_quark_share_files(share: &CloudShare) -> Result<Vec<CloudShareFile>> {
    let share_id = quark_share_id(&share.url)?;
    let password = share_password(share);
    let referer = "https://pan.quark.cn/";
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(35))
        .user_agent(CLOUD_SHARE_USER_AGENT)
        .build()
        .context("创建夸克分享解析客户端")?;

    let token_response = client
        .post("https://drive.quark.cn/1/clouddrive/share/sharepage/token?pr=ucpro&fr=pc")
        .header("Referer", referer)
        .header("Accept", "application/json")
        .json(&json!({ "pwd_id": share_id, "passcode": password }))
        .send()
        .context("请求夸克分享 token")?;
    let token_text = token_response.text().context("读取夸克分享 token 响应")?;
    let token_document: Value =
        serde_json::from_str(&token_text).context("夸克分享 token 响应不是 JSON")?;
    ensure_quark_success(&token_document)?;
    let stoken = token_document
        .get("data")
        .and_then(|data| data.get("stoken"))
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| anyhow!("夸克网盘没有返回分享 token（分享可能已失效或提取码错误）"))?
        .to_string();

    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    queue.push_back(("0".to_string(), String::new()));
    let mut visited = 0;
    let mut files = Vec::new();
    while let Some((parent, path)) = queue.pop_front() {
        if visited >= 14 {
            break;
        }
        visited += 1;
        let url = format!(
            "https://drive.quark.cn/1/clouddrive/share/sharepage/detail?pr=ucpro&fr=pc&pwd_id={}&stoken={}&pdir_fid={}&force=0&_page=1&_size=100&_sort={}",
            urlencoding::encode(&share_id),
            urlencoding::encode(&stoken),
            urlencoding::encode(&parent),
            urlencoding::encode("file_type:asc,file_name:asc")
        );
        let response = client
            .get(&url)
            .header("Referer", referer)
            .header("Accept", "application/json")
            .send()
            .context("请求夸克分享文件列表")?;
        let text = response.text().context("读取夸克分享文件列表")?;
        let document: Value = serde_json::from_str(&text).context("夸克分享文件列表不是 JSON")?;
        if let Some(code) = document.get("code").and_then(Value::as_i64) {
            if code != 0 {
                let message = document
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("未知错误");
                return Err(anyhow!("夸克网盘：{message} (code {code})"));
            }
        }
        let Some(list) = document
            .get("data")
            .and_then(|data| data.get("list"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in list {
            let name = item
                .get("file_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let fid = item.get("fid").and_then(Value::as_str).unwrap_or("").to_string();
            if name.is_empty() || fid.is_empty() {
                continue;
            }
            let is_folder = item.get("dir").and_then(Value::as_bool).unwrap_or(false);
            if is_folder {
                if visited < 14 {
                    queue.push_back((fid, format!("{path}{name}/")));
                }
                continue;
            }
            let size = value_i64(item.get("size")).unwrap_or(0);
            if !is_video_filename(&name) || size <= 5 * 1024 * 1024 {
                continue;
            }
            files.push(CloudShareFile {
                name,
                path: path.clone(),
                size,
                fid,
                fid_token: item
                    .get("share_fid_token")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                parent_id: parent.clone(),
            });
        }
    }
    files.sort_by(|left, right| right.size.cmp(&left.size));
    files.truncate(80);
    Ok(files)
}

pub fn quark_share_id(url: &str) -> Result<String> {
    let path_part = url.split('?').next().unwrap_or(url);
    let segments: Vec<&str> = path_part.split('/').filter(|part| !part.is_empty()).collect();
    let index = segments
        .iter()
        .position(|segment| *segment == "s")
        .ok_or_else(|| anyhow!("无法从夸克分享链接中取出分享 ID。"))?;
    let raw = segments
        .get(index + 1)
        .ok_or_else(|| anyhow!("无法从夸克分享链接中取出分享 ID。"))?;
    Ok(urlencoding::decode(raw)
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| raw.to_string()))
}

pub fn share_password(share: &CloudShare) -> String {
    if !share.password.trim().is_empty() {
        return share.password.trim().to_string();
    }
    let Some((_, query)) = share.url.split_once('?') else {
        return String::new();
    };
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key.eq_ignore_ascii_case("pwd") || key.eq_ignore_ascii_case("passcode") {
            return urlencoding::decode(value)
                .map(|decoded| decoded.into_owned())
                .unwrap_or_else(|_| value.to_string());
        }
    }
    String::new()
}

pub fn is_video_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".mkv", ".mp4", ".m4v", ".ts", ".m2ts", ".avi", ".mov", ".webm", ".wmv"]
        .iter()
        .any(|extension| lower.ends_with(extension))
}

fn quark_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(45))
        .user_agent(QUARK_USER_AGENT)
        .build()
        .context("创建夸克网盘 HTTP 客户端")
}

fn ensure_quark_success(document: &Value) -> Result<()> {
    if let Some(code) = document.get("code").and_then(Value::as_i64) {
        if code != 0 {
            let message = document
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("未知错误");
            return Err(anyhow!("夸克网盘：{message} (code {code})"));
        }
    }
    Ok(())
}

fn value_i64(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn shorten(text: &str) -> String {
    let trimmed: String = text.chars().take(200).collect();
    if trimmed.len() < text.len() {
        format!("{trimmed}…")
    } else {
        trimmed
    }
}

const BAIDU_BROWSER_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

fn baidu_api_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(45))
        .user_agent(BAIDU_BROWSER_UA)
        .build()
        .context("创建百度网盘 HTTP 客户端")
}

fn baidu_redirect_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(45))
        .user_agent(BAIDU_BROWSER_UA)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .context("创建百度网盘重定向客户端")
}

fn value_id_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn baidu_get_text(
    client: &reqwest::blocking::Client,
    url: &str,
    cookie: &str,
) -> Result<String> {
    let response = client
        .get(url)
        .header("Cookie", cookie)
        .header("User-Agent", BAIDU_BROWSER_UA)
        .header("Referer", "https://pan.baidu.com/disk/main")
        .send()
        .with_context(|| format!("请求百度网盘接口 {url}"))?;
    let status = response.status();
    let text = response.text().context("读取百度网盘响应")?;
    if !status.is_success() {
        return Err(anyhow!(
            "百度网盘 API 返回 HTTP {}：{}",
            status.as_u16(),
            shorten(&text)
        ));
    }
    Ok(text)
}

/// List a Baidu PCS folder. `dir` is a path (`"/"`, `"/CloudTV"`, ...).
pub fn list_baidu_folder(cookie: &str, dir: &str) -> Result<Vec<CloudFile>> {
    let dir = if dir.trim().is_empty() { "/" } else { dir };
    let client = baidu_api_client()?;
    let url = format!(
        "https://pan.baidu.com/rest/2.0/xpan/file?method=list&web=web&start=0&limit=100&dir={}",
        urlencoding::encode(dir)
    );
    let text = baidu_get_text(&client, &url, cookie)?;
    let document: Value = serde_json::from_str(&text).context("百度网盘列表不是 JSON")?;
    let errno = value_i64(document.get("errno")).unwrap_or(-1);
    if errno != 0 {
        let message = document
            .get("errmsg")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        return Err(anyhow!("百度网盘 errno {errno}：{message}"));
    }
    let mut files: Vec<CloudFile> = document
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|entry| {
            let name = entry
                .get("server_filename")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let fid = value_id_string(entry.get("fs_id"));
            if name.is_empty() || fid.is_empty() {
                return None;
            }
            let is_folder = value_i64(entry.get("isdir")).unwrap_or(0) == 1;
            let size = value_i64(entry.get("size")).unwrap_or(0);
            let path = entry
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("{}/{}", dir.trim_end_matches('/'), name));
            Some(CloudFile {
                fid,
                name,
                size,
                is_folder,
                path,
            })
        })
        .collect();
    files.sort_by(|left, right| {
        right
            .is_folder
            .cmp(&left.is_folder)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    Ok(files)
}

/// Resolve a Baidu file's signed streaming URL. First tries the mediainfo
/// VideoURL path (works for transferred videos), then the filemetas dlink
/// path, following redirects without Range before handing the URL to the
/// local Range proxy.
pub fn baidu_playback_url(cookie: &str, path: &str, fs_id: &str) -> Result<String> {
    let client = baidu_api_client()?;
    let media_url = format!(
        "https://pan.baidu.com/api/mediainfo?type=VideoURL&path={}&fs_id={}&devuid=0%251&clienttype=1&channel=android_15_25010PN30C_bd-netdisk_1523a&nom3u8=1&dlink=1&media=1&origin=dlna",
        urlencoding::encode(path),
        urlencoding::encode(fs_id)
    );
    if let Ok(text) = baidu_get_text(&client, &media_url, cookie) {
        if let Ok(document) = serde_json::from_str::<Value>(&text) {
            if value_i64(document.get("errno")).unwrap_or(0) == 0 {
                if let Some(dlink) = document
                    .get("info")
                    .and_then(|info| info.get("dlink"))
                    .and_then(Value::as_str)
                    .filter(|link| !link.trim().is_empty())
                {
                    return resolve_baidu_redirect(cookie, dlink);
                }
            }
        }
    }

    let target = serde_json::to_string(&vec![path])?;
    let url = format!(
        "https://pan.baidu.com/api/filemetas?target={}&dlink=1&web=5",
        urlencoding::encode(&target)
    );
    let text = baidu_get_text(&client, &url, cookie)?;
    let document: Value = serde_json::from_str(&text).context("百度网盘 filemetas 不是 JSON")?;
    let errno = value_i64(document.get("errno")).unwrap_or(-1);
    if errno != 0 {
        return Err(anyhow!("百度网盘 filemetas errno {errno}"));
    }
    let dlink = document
        .get("info")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|info| info.get("dlink"))
        .and_then(Value::as_str)
        .filter(|link| !link.trim().is_empty())
        .ok_or_else(|| anyhow!("百度网盘没有返回下载地址"))?;
    resolve_baidu_redirect(cookie, dlink)
}

fn resolve_baidu_redirect(cookie: &str, initial: &str) -> Result<String> {
    let client = baidu_redirect_client()?;
    let mut url = initial.to_string();
    for _ in 0..5 {
        let response = client
            .get(&url)
            .header("Cookie", cookie)
            .header("User-Agent", "netdisk")
            .header("Referer", "https://pan.baidu.com/")
            .send()
            .context("请求百度网盘下载地址")?;
        let status = response.status();
        if status.is_redirection() {
            if let Some(location) = response.headers().get("location").and_then(|value| value.to_str().ok()) {
                url = Url::parse(&url)
                    .context("解析百度下载地址")?
                    .join(location)
                    .context("拼接百度下载重定向")?
                    .to_string();
                continue;
            }
        }
        if !status.is_success() {
            return Err(anyhow!("百度网盘下载地址返回 HTTP {}", status.as_u16()));
        }
        return Ok(url);
    }
    Err(anyhow!("百度网盘下载地址重定向次数过多"))
}

// Baidu now redirects the old Android/netdisk UA from /s/<id> to /wap/init,
// which has no bdstoken and breaks share/list + verify. Use the desktop
// browser UA for the share page, verification and listing (same fix as the
// latest CloudTv.Desktop BaiduAccountService/BaiduShareService update).
const BAIDU_SHARE_UA: &str = BAIDU_BROWSER_UA;

struct BaiduShareContext {
    cookie: String,
    bdstoken: String,
    share_uk: String,
    share_id: String,
    feature: String,
}

fn baidu_share_feature(url: &str) -> Result<String> {
    let path = url.split('?').next().unwrap_or(url);
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let index = segments
        .iter()
        .position(|segment| *segment == "s")
        .ok_or_else(|| anyhow!("无法从百度网盘分享链接中取出分享 ID。"))?;
    let feature = urlencoding::decode(
        segments
            .get(index + 1)
            .ok_or_else(|| anyhow!("无法从百度网盘分享链接中取出分享 ID。"))?,
    )
    .map(|value| value.into_owned())
    .unwrap_or_else(|_| segments[index + 1].to_string());
    if !feature.starts_with('1') {
        return Err(anyhow!("这个百度网盘分享链接格式不受支持。"));
    }
    Ok(feature)
}

fn baidu_share_get(
    client: &reqwest::blocking::Client,
    url: &str,
    cookie: &str,
    ua: &str,
    referer: &str,
) -> Result<String> {
    let response = client
        .get(url)
        .header("Cookie", cookie)
        .header("User-Agent", ua)
        .header("Referer", referer)
        .send()
        .with_context(|| format!("请求百度网盘分享接口 {url}"))?;
    let status = response.status();
    let text = response.text().context("读取百度网盘分享响应")?;
    if !status.is_success() {
        return Err(anyhow!(
            "百度网盘分享接口返回 HTTP {}：{}",
            status.as_u16(),
            shorten(&text)
        ));
    }
    Ok(text)
}

fn baidu_share_post_form(
    client: &reqwest::blocking::Client,
    url: &str,
    cookie: &str,
    ua: &str,
    referer: &str,
    fields: &[(&str, &str)],
) -> Result<(String, Vec<String>)> {
    let body = fields
        .iter()
        .map(|(key, value)| format!("{}={}", urlencoding::encode(key), urlencoding::encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    let response = client
        .post(url)
        .header("Cookie", cookie)
        .header("User-Agent", ua)
        .header("Referer", referer)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .with_context(|| format!("POST 百度网盘分享接口 {url}"))?;
    let status = response.status();
    let set_cookies: Vec<String> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| value.split(';').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();
    let text = response.text().context("读取百度网盘分享 POST 响应")?;
    if !status.is_success() {
        return Err(anyhow!(
            "百度网盘分享 POST 返回 HTTP {}：{}",
            status.as_u16(),
            shorten(&text)
        ));
    }
    Ok((text, set_cookies))
}

fn capture_group(html: &str, pattern: &str) -> String {
    regex::Regex::new(pattern)
        .ok()
        .and_then(|regex| regex.captures(html))
        .and_then(|captures| captures.get(1))
        .map(|value| value.as_str().to_string())
        .unwrap_or_default()
}

fn baidu_share_context(cookie: &str, share: &CloudShare) -> Result<BaiduShareContext> {
    let feature = baidu_share_feature(&share.url)?;
    let client = baidu_api_client()?;
    let page_url = format!("https://pan.baidu.com/s/{feature}");
    let html = baidu_share_get(
        &client,
        &page_url,
        cookie,
        BAIDU_SHARE_UA,
        "https://pan.baidu.com/disk/home",
    )?;
    if html.contains("error-404")
        || html.contains("platform-non-found")
        || html.contains("百度网盘-链接不存在")
        || html.contains("分享的文件已经被取消")
    {
        return Err(anyhow!("这个百度网盘分享链接已失效或不存在。"));
    }
    let bdstoken = capture_group(&html, r#""bdstoken"\s*:\s*"([^"]+)""#);
    let share_uk = capture_group(&html, r#""share_uk"\s*:\s*"?(\d+)"?"#);
    let share_id = capture_group(&html, r#""shareid"\s*:\s*"?(\d+)"?"#);
    if bdstoken.is_empty() || share_uk.is_empty() || share_id.is_empty() {
        return Err(anyhow!(
            "百度分享页没有返回有效 token，可能需要重新登录百度网盘。"
        ));
    }
    let mut effective_cookie = cookie.to_string();
    let password = share_password(share);
    if !password.is_empty() {
        let verify_url = format!(
            "https://pan.baidu.com/share/verify?shareid={}&time={}&clienttype=1&uk={}",
            urlencoding::encode(&share_id),
            chrono::Utc::now().timestamp_millis(),
            urlencoding::encode(&share_uk)
        );
        let (body, set_cookies) = baidu_share_post_form(
            &client,
            &verify_url,
            &effective_cookie,
            BAIDU_SHARE_UA,
            &page_url,
            &[
                ("pwd", password.as_str()),
                ("vcode", "null"),
                ("vcode_str", "null"),
                ("bdstoken", bdstoken.as_str()),
            ],
        )?;
        let document: Value = serde_json::from_str(&body).context("百度分享验证响应不是 JSON")?;
        let errno = value_i64(document.get("errno")).unwrap_or(-1);
        if errno != 0 {
            return Err(anyhow!(
                "{}",
                if errno == -9 {
                    "百度网盘提取码错误。".to_string()
                } else {
                    format!("百度网盘分享验证失败（errno {errno}）。")
                }
            ));
        }
        if !set_cookies.is_empty() {
            effective_cookie.push_str("; ");
            effective_cookie.push_str(&set_cookies.join("; "));
        }
    }
    Ok(BaiduShareContext {
        cookie: effective_cookie,
        bdstoken,
        share_uk,
        share_id,
        feature,
    })
}

/// Resolve a public Baidu share into video files using the logged-in cookie.
/// Mirrors CloudTv.Desktop.Services.BaiduShareService.ListFilesAsync.
pub fn list_baidu_share_files(share: &CloudShare, cookie: &str) -> Result<Vec<CloudShareFile>> {
    let context = baidu_share_context(cookie, share)?;
    let client = baidu_api_client()?;
    let mut queue: VecDeque<Option<String>> = VecDeque::new();
    queue.push_back(None);
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut files = Vec::new();
    let shorturl = context.feature.strip_prefix('1').unwrap_or(&context.feature);
    let referer = format!("https://pan.baidu.com/s/{}", context.feature);
    while let Some(directory) = queue.pop_front() {
        if visited.len() >= 24 {
            break;
        }
        let key = directory.clone().unwrap_or_default();
        if !visited.insert(key) {
            continue;
        }
        let dir_query = directory
            .as_ref()
            .map(|dir| format!("&dir={}", urlencoding::encode(dir)))
            .unwrap_or_default();
        let list_url = format!(
            "https://pan.baidu.com/share/list?bdstoken={}&root={}&web=5&app_id=250528&shorturl={}&channel=chunlei&page=1&num=100&order=time&desc=1{dir_query}",
            urlencoding::encode(&context.bdstoken),
            if directory.is_none() { "1" } else { "0" },
            urlencoding::encode(shorturl)
        );
        let text = match baidu_share_get(
            &client,
            &list_url,
            &context.cookie,
            BAIDU_BROWSER_UA,
            &referer,
        ) {
            Ok(text) => text,
            Err(_) => continue,
        };
        let document: Value = match serde_json::from_str(&text) {
            Ok(document) => document,
            Err(_) => continue,
        };
        if value_i64(document.get("errno")).unwrap_or(-1) != 0 {
            continue;
        }
        let Some(entries) = document.get("list").and_then(Value::as_array) else {
            continue;
        };
        for entry in entries {
            let name = entry
                .get("server_filename")
                .and_then(Value::as_str)
                .unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let path = entry
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if value_i64(entry.get("isdir")).unwrap_or(0) == 1 {
                if !path.is_empty() && queue.len() < 80 {
                    queue.push_back(Some(path));
                }
                continue;
            }
            let size = value_i64(entry.get("size")).unwrap_or(0);
            if !is_video_filename(name) || size < 5 * 1024 * 1024 {
                continue;
            }
            let directory_path = if let Some(index) = path.rfind('/') {
                path[..=index].to_string()
            } else {
                directory.clone().unwrap_or_default()
            };
            files.push(CloudShareFile {
                name: name.to_string(),
                path: directory_path,
                size,
                fid: value_id_string(entry.get("fs_id")),
                fid_token: String::new(),
                parent_id: directory.clone().unwrap_or_default(),
            });
        }
    }
    files.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.name.cmp(&right.name))
    });
    files.truncate(100);
    Ok(files)
}

/// Transfer a Baidu share file into `/CloudTV` (reuse an existing file) and
/// resolve its signed playback URL.
pub fn prepare_baidu_share_playback(
    cookie: &str,
    share: &CloudShare,
    file: &CloudShareFile,
) -> Result<String> {
    let context = baidu_share_context(cookie, share)?;
    let client = baidu_api_client()?;
    let share_page = format!("https://pan.baidu.com/s/{}", context.feature);
    let existing = list_baidu_folder(&context.cookie, "/CloudTV")
        .ok()
        .and_then(|files| files.into_iter().find(|entry| !entry.is_folder && entry.name == file.name));
    let target = if let Some(existing) = existing {
        existing
    } else {
        let fsid_list = format!("[{}]", file.fid);
        let query = format!(
            "app_id=250528&channel=chunlei&clienttype=0&web=1&bdstoken={}&from={}&shareid={}&filename={}&item_num=1&fs_id={}&referer={}",
            urlencoding::encode(&context.bdstoken),
            urlencoding::encode(&context.share_uk),
            urlencoding::encode(&context.share_id),
            urlencoding::encode(&file.name),
            urlencoding::encode(&fsid_list),
            urlencoding::encode(&share_page)
        );
        let transfer_url = format!("https://pan.baidu.com/share/transfer?{query}");
        let (body, _) = baidu_share_post_form(
            &client,
            &transfer_url,
            &context.cookie,
            BAIDU_BROWSER_UA,
            &share_page,
            &[("fsidlist", fsid_list.as_str()), ("path", "/CloudTV")],
        )?;
        let document: Value = serde_json::from_str(&body).context("百度转存响应不是 JSON")?;
        let errno = value_i64(document.get("errno")).unwrap_or(-1);
        if errno != 0 && errno != 2 {
            let message = document
                .get("show_msg")
                .and_then(Value::as_str)
                .unwrap_or("");
            return Err(anyhow!("百度网盘转存失败（errno {errno}）：{message}"));
        }
        let mut found = list_baidu_folder(&context.cookie, "/CloudTV")
            .ok()
            .and_then(|files| files.into_iter().find(|entry| !entry.is_folder && entry.name == file.name));
        if found.is_none() {
            std::thread::sleep(Duration::from_millis(800));
            found = list_baidu_folder(&context.cookie, "/CloudTV")
                .ok()
                .and_then(|files| files.into_iter().find(|entry| !entry.is_folder && entry.name == file.name));
        }
        found.ok_or_else(|| anyhow!("百度网盘没有确认转存完成，请稍后在 /CloudTV 里查看。"))?
    };
    let path = if target.path.is_empty() {
        format!("/CloudTV/{}", file.name)
    } else {
        target.path.clone()
    };
    baidu_playback_url(&context.cookie, &path, &target.fid)
}

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        data_in: *const DataBlob,
        description: *const u16,
        optional_entropy: *const DataBlob,
        reserved: *mut c_void,
        prompt: *mut c_void,
        flags: u32,
        data_out: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        data_in: *const DataBlob,
        description: *mut *mut u16,
        optional_entropy: *const DataBlob,
        reserved: *mut c_void,
        prompt: *mut c_void,
        flags: u32,
        data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

/// Windows DPAPI protect with CurrentUser scope and application entropy.
fn protect_dpapi(plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    if plain.is_empty() {
        return Err(anyhow!("DPAPI 明文为空"));
    }
    let mut input = DataBlob {
        cb_data: plain.len() as u32,
        pb_data: plain.as_ptr() as *mut u8,
    };
    let entropy_blob = DataBlob {
        cb_data: entropy.len() as u32,
        pb_data: entropy.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &mut input as *mut DataBlob,
            std::ptr::null(),
            &entropy_blob,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(anyhow!(
            "DPAPI 加密失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    let bytes = unsafe {
        let slice = std::slice::from_raw_parts(output.pb_data, output.cb_data as usize);
        let copy = slice.to_vec();
        LocalFree(output.pb_data as *mut c_void);
        copy
    };
    Ok(bytes)
}

/// Save a cookie for one provider into the shared DPAPI cloud-session.json,
/// preserving the other provider's session. Used by the Rust login window.
pub fn save_session(root: &Path, provider: &str, cookie: &str) -> Result<()> {
    if cookie.trim().is_empty() {
        return Err(anyhow!("登录会话为空"));
    }
    let protected = protect_dpapi(cookie.as_bytes(), DPAPI_ENTROPY)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(protected);
    let path = root.join("cloud-session.json");
    let mut document: Value = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "version": 2, "sessions": {} }));
    let object = document.as_object_mut().ok_or_else(|| anyhow!("会话文件格式不正确"))?;
    if !object.get("sessions").is_some_and(Value::is_object) {
        object.insert("sessions".to_string(), json!({}));
    }
    object.insert("version".to_string(), json!(2));
    object
        .get_mut("sessions")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| anyhow!("会话文件 sessions 字段无效"))?
        .insert(
            provider.to_ascii_lowercase(),
            json!({
                "protectedCookie": encoded,
                "savedAt": chrono::Local::now().to_rfc3339(),
            }),
        );
    fs::create_dir_all(root)?;
    let text = serde_json::to_string_pretty(&document)?;
    let temp = root.join("cloud-session.json.tmp");
    fs::write(&temp, text.as_bytes())?;
    if fs::rename(&temp, &path).is_err() {
        if path.is_file() {
            let _ = fs::remove_file(&path);
        }
        if let Err(error) = fs::rename(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(error.into());
        }
    }
    Ok(())
}

/// Windows DPAPI unprotect with CurrentUser scope and application entropy.
fn unprotect_dpapi(protected: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    if protected.is_empty() {
        return Err(anyhow!("DPAPI 密文为空"));
    }
    let mut input = DataBlob {
        cb_data: protected.len() as u32,
        pb_data: protected.as_ptr() as *mut u8,
    };
    let entropy_blob = DataBlob {
        cb_data: entropy.len() as u32,
        pb_data: entropy.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut input as *mut DataBlob,
            std::ptr::null_mut(),
            &entropy_blob,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(anyhow!(
            "DPAPI 解密失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    let bytes = unsafe {
        let slice = std::slice::from_raw_parts(output.pb_data, output.cb_data as usize);
        let copy = slice.to_vec();
        LocalFree(output.pb_data as *mut c_void);
        copy
    };
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_file_helpers() {
        let video = CloudFile {
            fid: "f".into(),
            name: "Movie.1080p.MKV".into(),
            size: 2 * 1024 * 1024 * 1024,
            is_folder: false,
            path: String::new(),
        };
        assert!(video.is_video());
        assert_eq!(video.size_text(), "2.00 GB");
        let folder = CloudFile {
            fid: "d".into(),
            name: "TVCloud".into(),
            size: 0,
            is_folder: true,
            path: String::new(),
        };
        assert!(!folder.is_video());
        assert_eq!(folder.size_text(), "文件夹");
    }

    #[test]
    fn session_dpapi_roundtrip_and_preserves_other_provider() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join(format!("cloud-session-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        save_session(&root, "quark", "a=1; b=2").unwrap();
        save_session(&root, "baidu", "BDUSS=xyz").unwrap();
        assert_eq!(load_session(&root, "quark").unwrap().cookie, "a=1; b=2");
        assert_eq!(load_session(&root, "baidu").unwrap().cookie, "BDUSS=xyz");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore]
    fn live_probe_quark_share_search_and_files() {
        let shares = search_quark_shares("沙丘").expect("PanSou search failed");
        eprintln!("share count={}", shares.len());
        for share in shares.iter().take(3) {
            eprintln!("share note={} url={} pwd={}", share.note, share.url, share.password);
        }
        let mut count = 0;
        for share in shares.iter().take(3) {
            match list_quark_share_files(share) {
                Ok(files) => {
                    eprintln!("files for {} = {}", share.url, files.len());
                    for file in files.iter().take(3) {
                        eprintln!("  {} | {} | {}", file.name, file.size_text(), file.path);
                    }
                    count += files.len();
                    if !files.is_empty() {
                        break;
                    }
                }
                Err(error) => eprintln!("files error for {}: {error:#}", share.url),
            }
        }
        assert!(count > 0, "no share files parsed");
    }

    #[test]
    #[ignore]
    fn live_probe_quark_share_reuse_playback() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(".tvcloud-build")
            .join("gpui-data-preview");
        let session = load_session(&root, "quark").expect("needs a copied quark cloud-session");
        let share = CloudShare {
            provider: "quark".into(),
            url: "https://pan.quark.cn/s/23a0174e7eb9".into(),
            password: String::new(),
            note: "Interstellar existing share".into(),
            source: "probe".into(),
        };
        let files = list_quark_share_files(&share).expect("list share failed");
        eprintln!("share files={}", files.len());
        let target = files
            .iter()
            .find(|file| file.name.contains("Interstellar"))
            .or_else(|| files.first())
            .expect("no share video file");
        eprintln!("target={} size={}", target.name, target.size);
        let url = prepare_quark_share_playback(&session.cookie, &share, target)
            .expect("prepare share playback failed");
        let host = url.split('/').nth(2).unwrap_or("?");
        eprintln!("download url host={host} len={}", url.len());
        assert!(url.starts_with("http"));
    }

    #[test]
    #[ignore]
    fn live_probe_quark_fresh_transfer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(".tvcloud-build")
            .join("gpui-data-preview");
        let session = load_session(&root, "quark").expect("needs a copied quark cloud-session");
        let share = CloudShare {
            provider: "quark".into(),
            url: "https://pan.quark.cn/s/83a867ba90d2".into(),
            password: String::new(),
            note: "Love Death and Robots small episode".into(),
            source: "probe".into(),
        };
        let files = list_quark_share_files(&share).expect("list share failed");
        let target = files
            .iter()
            .find(|file| file.name.contains("All Through The House"))
            .expect("target small episode not found");
        eprintln!("fresh transfer target: {} ({} bytes)", target.name, target.size);
        let url = prepare_quark_share_playback(&session.cookie, &share, target)
            .expect("fresh quark transfer failed");
        eprintln!("fresh transfer download url host={}", url.split('/').nth(2).unwrap_or("?"));
        assert!(url.starts_with("http"));

        // Verify it really landed in TVCloud/<shareId>/.
        let root_files = list_quark_folder(&session.cookie, "0").expect("list own root");
        let tvcloud = root_files
            .iter()
            .find(|file| file.is_folder && file.name == "TVCloud")
            .expect("TVCloud folder missing");
        let tvcloud_files = list_quark_folder(&session.cookie, &tvcloud.fid).expect("list TVCloud");
        let destination = tvcloud_files
            .iter()
            .find(|file| file.is_folder && file.name == "83a867ba90d2")
            .expect("new share destination folder missing");
        let saved = list_quark_folder(&session.cookie, &destination.fid).expect("list new destination");
        for file in &saved {
            eprintln!("saved: {} | {}", file.name, file.size);
        }
        assert!(
            saved
                .iter()
                .any(|file| file.name == target.name && file.size == target.size),
            "fresh transfer target not visible in TVCloud/83a867ba90d2"
        );
    }

    #[test]
    #[ignore]
    fn live_probe_baidu_own_files() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(".tvcloud-build")
            .join("gpui-data-preview");
        let session = load_session(&root, "baidu").expect("needs baidu DPAPI session");
        let root_files = list_baidu_folder(&session.cookie, "/").expect("baidu root list failed");
        eprintln!("baidu root files={}", root_files.len());
        for file in root_files.iter().take(8) {
            eprintln!("  {} | folder={} | {}", file.name, file.is_folder, file.path);
        }
        let cloudtv = root_files
            .iter()
            .find(|file| file.is_folder && file.name == "CloudTV")
            .expect("CloudTV folder missing");
        let files = list_baidu_folder(&session.cookie, &cloudtv.path).expect("baidu CloudTV list failed");
        eprintln!("baidu CloudTV files={}", files.len());
        for file in files.iter().take(10) {
            eprintln!("  {} | {} | {}", file.name, file.size_text(), file.path);
        }
        let video = files
            .iter()
            .find(|file| !file.is_folder && file.is_video())
            .expect("no video in Baidu CloudTV");
        let url = baidu_playback_url(&session.cookie, &video.path, &video.fid)
            .expect("baidu playback URL resolution failed");
        eprintln!("baidu signed url host={} len={}", url.split('/').nth(2).unwrap_or("?"), url.len());
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(45))
            .build()
            .unwrap();
        let response = client
            .get(&url)
            .header("Range", "bytes=0-65535")
            .header("User-Agent", "netdisk")
            .send()
            .expect("baidu range request failed");
        eprintln!("baidu range status={} content-range={:?}", response.status(), response.headers().get("content-range"));
        assert!(response.status().is_success());
    }

    #[test]
    #[ignore]
    fn live_probe_baidu_share_search_and_list() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(".tvcloud-build")
            .join("gpui-data-preview");
        let session = load_session(&root, "baidu").expect("needs baidu DPAPI session");
        let shares = search_baidu_shares("流浪地球").expect("baidu share search failed");
        eprintln!("baidu shares={}", shares.len());
        for share in shares.iter().take(2) {
            eprintln!("  {} pwd={} {}", share.note, share.password, share.url);
        }
        let mut total = 0;
        for share in shares.iter().take(4) {
            match list_baidu_share_files(share, &session.cookie) {
                Ok(files) => {
                    eprintln!("files for {} = {}", share.url, files.len());
                    for file in files.iter().take(3) {
                        eprintln!("  {} | {} | {}", file.name, file.size, file.path);
                    }
                    total += files.len();
                    if total > 0 { break; }
                }
                Err(error) => eprintln!("list {} failed: {error:#}", share.url),
            }
        }
        assert!(total > 0, "no baidu share files parsed");
    }

}
