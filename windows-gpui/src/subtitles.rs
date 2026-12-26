//! Online subtitles from the public Stremio OpenSubtitles v3 addon.
//! Ported from the C# OnlineSubtitleService.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::models::MediaItem;

#[derive(Clone, Debug)]
pub struct OnlineSubtitle {
    pub id: String,
    pub url: String,
    pub language: String,
    pub file_name: String,
    pub release_name: String,
    pub encoding: String,
    pub fps: f64,
}

impl OnlineSubtitle {
    pub fn language_label(&self) -> String {
        match self.language.to_ascii_lowercase().as_str() {
            "zho" | "chi" | "zh" | "zh-cn" | "zh-tw" | "chs" | "cht" => "中文".to_string(),
            "eng" | "en" => "English".to_string(),
            "jpn" | "ja" => "日本語".to_string(),
            "kor" | "ko" => "한국어".to_string(),
            "spa" | "es" => "Español".to_string(),
            "fra" | "fre" | "fr" => "Français".to_string(),
            "deu" | "ger" | "de" => "Deutsch".to_string(),
            other => other.to_uppercase(),
        }
    }

    pub fn display_text(&self) -> String {
        let name = if !self.file_name.trim().is_empty() {
            self.file_name.trim()
        } else if !self.release_name.trim().is_empty() {
            self.release_name.trim()
        } else {
            self.id.as_str()
        };
        let mut text = format!("{} · {name}", self.language_label());
        if self.fps > 0.0 {
            text.push_str(&format!(" · {:.3}fps", self.fps));
        }
        text
    }
}

pub fn search(item: &MediaItem, season: i32, episode: i32) -> Result<Vec<OnlineSubtitle>> {
    let imdb_id = item.imdb_id.trim();
    if !imdb_id.to_ascii_lowercase().starts_with("tt") {
        return Ok(Vec::new());
    }
    let kind = if item.is_series() { "series" } else { "movie" };
    let id = if item.is_series() {
        format!("{imdb_id}:{}:{}", season.max(1), episode.max(1))
    } else {
        imdb_id.to_string()
    };
    let url = format!(
        "https://opensubtitles-v3.strem.io/subtitles/{kind}/{}.json",
        urlencoding::encode(&id)
    );
    let client = subtitle_client()?;
    let response = client.get(&url).send().context("请求 OpenSubtitles 字幕列表")?;
    if response.status().as_u16() == 404 {
        return Ok(Vec::new());
    }
    let response = response.error_for_status().context("OpenSubtitles HTTP 错误")?;
    let document: Value = response.json().context("OpenSubtitles JSON")?;
    let entries = document
        .get("subtitles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut results = Vec::new();
    for entry in entries {
        let Some(subtitle_url) = entry.get("url").and_then(Value::as_str) else {
            continue;
        };
        if subtitle_url.trim().is_empty() {
            continue;
        }
        let field = |name: &str| {
            entry
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let id = match field("id") {
            value if !value.is_empty() => value,
            _ => subtitle_url.to_string(),
        };
        results.push(OnlineSubtitle {
            id,
            url: subtitle_url.to_string(),
            language: field("lang"),
            file_name: field("subtitleFileName"),
            release_name: field("movieReleaseName"),
            encoding: field("SubEncoding"),
            fps: entry
                .get("fpsMilli")
                .and_then(Value::as_f64)
                .map(|fps| fps / 1000.0)
                .unwrap_or(0.0),
        });
    }
    results.sort_by_key(|subtitle| match subtitle.language_label().as_str() {
        "中文" => 0,
        "English" => 1,
        _ => 2,
    });
    results.truncate(40);
    Ok(results)
}

pub fn download(subtitle: &OnlineSubtitle, data_root: &Path) -> Result<PathBuf> {
    let lower_name = subtitle.file_name.to_ascii_lowercase();
    let extension = [".srt", ".ass", ".ssa", ".vtt"]
        .iter()
        .find(|extension| lower_name.ends_with(**extension))
        .copied()
        .unwrap_or(".srt");
    let safe_id: String = subtitle
        .id
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(80)
        .collect();
    let safe_id = if safe_id.is_empty() { "online".to_string() } else { safe_id };
    let directory = data_root.join("subtitles");
    std::fs::create_dir_all(&directory).context("创建字幕缓存目录")?;
    let path = directory.join(format!("{safe_id}{extension}"));
    if let Ok(metadata) = std::fs::metadata(&path) {
        if metadata.len() > 0 {
            return Ok(path);
        }
    }
    let client = subtitle_client()?;
    let response = client
        .get(&subtitle.url)
        .send()
        .context("下载字幕")?
        .error_for_status()
        .context("下载字幕 HTTP 错误")?;
    let bytes = response.bytes().context("读取字幕内容")?;
    if bytes.is_empty() {
        return Err(anyhow::anyhow!("字幕文件为空"));
    }
    let temp = path.with_extension(format!("{extension}.tmp"));
    std::fs::write(&temp, &bytes)?;
    std::fs::rename(&temp, &path).or_else(|error| {
        let _ = std::fs::remove_file(&temp);
        if path.is_file() {
            Ok(())
        } else {
            Err(error)
        }
    })?;
    Ok(path)
}

fn subtitle_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(25))
        .user_agent("CloudTV-Next/0.1")
        .build()
        .context("创建字幕 HTTP 客户端")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn live_probe_online_subtitles() {
        let item = MediaItem {
            id: "tt0816692".into(),
            imdb_id: "tt0816692".into(),
            title: "星际穿越".into(),
            kind: "movie".into(),
            ..Default::default()
        };
        let results = search(&item, 0, 0).expect("subtitle search failed");
        eprintln!("subtitle results={}", results.len());
        for subtitle in results.iter().take(3) {
            eprintln!("  {}", subtitle.display_text());
        }
        assert!(!results.is_empty());
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join("subtitle-probe");
        let path = download(&results[0], &root).expect("subtitle download failed");
        let size = std::fs::metadata(&path).unwrap().len();
        eprintln!("downloaded {} ({} bytes)", path.display(), size);
        assert!(size > 100);
    }
}
