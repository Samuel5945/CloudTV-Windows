//! Torrentio + Knaben free-magnet search, ported from the C# client.
//! Magnet candidates are the fallback path in the rewrite; cloud/direct links
//! will be merged ahead of them.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use anyhow::{Context, Result, anyhow};
use regex::Regex;
use serde_json::Value;

use crate::models::{AppSettings, MediaItem, SourceCandidate};

const TORRENTIO_BASE: &str = "https://torrentio.strem.fun";
const KNABEN_API: &str = "https://api.knaben.org/v2/search";

const TRACKERS: [&str; 9] = [
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://tracker.tiny-vps.com:6969/announce",
    "udp://tracker.theoks.net:6969/announce",
    "udp://tracker.dler.org:6969/announce",
];

const STOP_WORDS: [&str; 5] = ["the", "a", "an", "of", "and"];

fn regex(cell: &'static OnceLock<Regex>, pattern: &'static str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid built-in regex"))
}

fn hash_regex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"^[0-9a-fA-F]{40}$")
}

fn torrentio_seeders() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"👤\s*(\d+)")
}

fn torrentio_size() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"💾\s*(\d+(?:\.\d+)?)\s*(KB|MB|GB|TB)\b")
}

fn year_regex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"\b((?:19|20)\d{2})\b")
}

fn resolution_regex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"(?i)(2160p|1440p|1080p|720p|480p|4k|uhd)",
    )
}

fn extra_regex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"(?i)(?:^|[.\s_\-\[\(])(trailer|teaser|sample)(?:[.\s_\]\)\-]|$)",
    )
}

#[derive(Clone, Debug)]
struct Draft {
    hash: String,
    file_name: String,
    bytes: i64,
    seeders: i32,
    file_index: Option<i32>,
    magnet_uri: Option<String>,
    origin: String,
}

/// Query Torrentio and Knaben (respecting the settings toggles), merge by
/// info hash + file index, and sort by seeders.
pub fn search(
    client: &reqwest::blocking::Client,
    item: &MediaItem,
    season: i32,
    episode: i32,
    settings: &AppSettings,
) -> Result<Vec<SourceCandidate>> {
    if item.is_series() && (season <= 0 || episode <= 0) {
        return Err(anyhow!("剧集片源需要先选择季和集。"));
    }

    let mut drafts = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut task_count = 0;

    if settings.enable_torrentio && item.imdb_id.to_ascii_lowercase().starts_with("tt") {
        task_count += 1;
        match search_torrentio(client, item, season, episode) {
            Ok(found) => drafts.extend(found),
            Err(error) => errors.push(format!("Torrentio: {error:#}")),
        }
    }

    if settings.enable_knaben {
        task_count += 1;
        match search_knaben(client, item, season, episode) {
            Ok(found) => drafts.extend(found),
            Err(error) => errors.push(format!("Knaben: {error:#}")),
        }
    }

    if task_count == 0 {
        return Err(anyhow!(
            "没有启用的片源搜索来源。请到「设置 → 片源搜索来源」开启 Torrentio 或 Knaben。"
        ));
    }

    let merged = merge(drafts);
    let mut candidates: Vec<SourceCandidate> = merged.into_values().map(to_candidate).collect();
    if candidates.is_empty() && errors.len() == task_count {
        return Err(anyhow!("片源搜索暂时不可用：{}", errors.join("; ")));
    }

    candidates.sort_by(|a, b| {
        b.seeders
            .unwrap_or(-1)
            .cmp(&a.seeders.unwrap_or(-1))
            .then_with(|| b.score.cmp(&a.score))
    });
    candidates.truncate(24);
    Ok(candidates)
}

fn search_torrentio(
    client: &reqwest::blocking::Client,
    item: &MediaItem,
    season: i32,
    episode: i32,
) -> Result<Vec<Draft>> {
    let kind = if item.is_series() { "series" } else { "movie" };
    let video_id = if item.is_series() {
        format!("{}:{season}:{episode}", item.imdb_id)
    } else {
        item.imdb_id.clone()
    };
    let url = format!("{TORRENTIO_BASE}/stream/{kind}/{video_id}.json");
    let response = client.get(&url).send().context("requesting Torrentio")?;
    let response = response.error_for_status().context("Torrentio HTTP error")?;
    let document: Value = response.json().context("Torrentio JSON")?;
    let streams = document
        .get("streams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut drafts = Vec::new();
    for entry in streams {
        let Some(hash) = entry.get("infoHash").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if !hash_regex().is_match(hash) {
            continue;
        }

        let title = entry.get("title").and_then(Value::as_str).unwrap_or("");
        let filename = entry
            .get("behaviorHints")
            .and_then(|hints| hints.get("filename"))
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| title.lines().next().unwrap_or("").trim());
        let filename = filename.trim();
        if filename.len() < 8 || filename.len() > 512 {
            continue;
        }

        let Some(seeders) = torrentio_seeders()
            .captures(title)
            .and_then(|captures| captures.get(1))
            .and_then(|value| value.as_str().parse::<i32>().ok())
        else {
            continue;
        };
        let Some(size_captures) = torrentio_size().captures(title) else {
            continue;
        };
        let Some(amount) = size_captures
            .get(1)
            .and_then(|value| value.as_str().parse::<f64>().ok())
        else {
            continue;
        };
        let unit = size_captures.get(2).map(|value| value.as_str()).unwrap_or("GB");
        let power = match unit {
            "KB" => 1.0,
            "MB" => 2.0,
            "GB" => 3.0,
            "TB" => 4.0,
            _ => 0.0,
        };
        let bytes = (amount * 1024f64.powf(power)).round() as i64;
        if bytes < 20 * 1024 * 1024 || seeders < 0 || looks_like_extra(filename) {
            continue;
        }

        let file_index = entry
            .get("fileIdx")
            .and_then(Value::as_i64)
            .filter(|index| *index >= 0)
            .map(|index| index as i32);

        drafts.push(Draft {
            hash: hash.to_lowercase(),
            file_name: filename.to_string(),
            bytes,
            seeders,
            file_index,
            magnet_uri: None,
            origin: "Torrentio".to_string(),
        });
    }
    Ok(drafts)
}

fn search_knaben(
    client: &reqwest::blocking::Client,
    item: &MediaItem,
    season: i32,
    episode: i32,
) -> Result<Vec<Draft>> {
    let mut names: Vec<String> = Vec::new();
    for name in [item.original_title.trim(), item.title.trim()] {
        if !name.is_empty() && !names.iter().any(|existing| existing.eq_ignore_ascii_case(name)) {
            names.push(name.to_string());
        }
    }
    let suffix = if item.is_series() {
        format!("S{season:02}E{episode:02}")
    } else if item.year > 0 {
        item.year.to_string()
    } else {
        String::new()
    };
    let queries: Vec<String> = names
        .into_iter()
        .map(|name| format!("{name} {suffix}").trim().to_string())
        .filter(|query| !query.is_empty())
        .take(2)
        .collect();

    let mut all = Vec::new();
    let mut last_error: Option<anyhow::Error> = None;
    for query in queries {
        let url = format!(
            "{KNABEN_API}?q={}&o=seeders&d=desc&s=60&c=2000000,3000000,6000000",
            urlencoding::encode(&query)
        );
        let response = match client.get(&url).send().and_then(|response| response.error_for_status()) {
            Ok(response) => response,
            Err(error) => {
                last_error = Some(anyhow!(error));
                continue;
            }
        };
        let document: Value = match response.json() {
            Ok(document) => document,
            Err(error) => {
                last_error = Some(anyhow!(error));
                continue;
            }
        };
        let Some(hits) = document.get("hits").and_then(Value::as_array) else {
            continue;
        };
        for hit in hits {
            let Some(title) = hit.get("title").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            let Some(hash) = hit.get("hash").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if title.is_empty() || !hash_regex().is_match(hash) {
                continue;
            }
            let Some(bytes) = hit.get("bytes").and_then(Value::as_i64) else {
                continue;
            };
            if bytes < 20 * 1024 * 1024 || looks_like_extra(title) {
                continue;
            }

            let live = hit.get("liveSeeders").and_then(Value::as_i64).unwrap_or(0);
            let listed = hit.get("seeders").and_then(Value::as_i64).unwrap_or(0);
            let seeders = (if live > 0 { live } else { listed }).clamp(0, i32::MAX as i64) as i32;
            if !matches(item, title, season, episode) {
                continue;
            }

            let magnet = hit
                .get("magnetUrl")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(str::to_string);
            all.push(Draft {
                hash: hash.to_lowercase(),
                file_name: title.to_string(),
                bytes,
                seeders,
                file_index: None,
                magnet_uri: magnet,
                origin: "Knaben".to_string(),
            });
        }
    }

    if all.is_empty() {
        if let Some(error) = last_error {
            return Err(error);
        }
    }
    Ok(all)
}

fn looks_like_extra(name: &str) -> bool {
    extra_regex().is_match(name)
}

fn matches(item: &MediaItem, candidate: &str, season: i32, episode: i32) -> bool {
    if item.is_series() && !episode_matches(candidate, season, episode) {
        return false;
    }
    if item.year > 0 {
        let years: Vec<String> = year_regex()
            .captures_iter(candidate)
            .filter_map(|captures| captures.get(1).map(|value| value.as_str().to_string()))
            .collect();
        if !years.is_empty() && !years.iter().any(|year| year == &item.year.to_string()) {
            return false;
        }
    }
    let tokens = normalize(candidate);
    if tokens.is_empty() {
        return false;
    }
    name_matches(&item.title, &tokens) || name_matches(&item.original_title, &tokens)
}

fn name_matches(name: &str, candidate_tokens: &HashSet<String>) -> bool {
    if name.trim().is_empty() {
        return false;
    }
    let tokens: Vec<String> = normalize(name)
        .into_iter()
        .filter(|token| !STOP_WORDS.contains(&token.as_str()) && token.chars().count() >= 2)
        .collect();
    !tokens.is_empty() && tokens.iter().all(|token| candidate_tokens.contains(token))
}

fn normalize(value: &str) -> HashSet<String> {
    value
        .to_lowercase()
        .chars()
        .map(|character| if character.is_alphanumeric() { character } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn episode_matches(name: &str, season: i32, episode: i32) -> bool {
    let season_pattern = format!(r"(?i)(?:^|[^a-z0-9])s0*{season}[ ._\-]*e0*{episode}(?:[^0-9]|$)");
    if Regex::new(&season_pattern)
        .map(|regex| regex.is_match(name))
        .unwrap_or(false)
    {
        return true;
    }
    let cross_pattern = format!(r"(?i)(?:^|[^0-9]){season}x0*{episode}(?:[^0-9]|$)");
    Regex::new(&cross_pattern)
        .map(|regex| regex.is_match(name))
        .unwrap_or(false)
}

fn merge(drafts: Vec<Draft>) -> HashMap<String, Draft> {
    let mut merged: HashMap<String, Draft> = HashMap::new();
    for draft in drafts {
        let key = match draft.file_index {
            Some(index) => format!("{}:{index}", draft.hash),
            None => draft.hash.clone(),
        };
        match merged.get_mut(&key) {
            None => {
                merged.insert(key, draft);
            }
            Some(current) => {
                current.seeders = current.seeders.max(draft.seeders);
                if current.file_index.is_none() {
                    current.file_index = draft.file_index;
                }
                if current.magnet_uri.is_none() {
                    current.magnet_uri = draft.magnet_uri;
                }
                if !current
                    .origin
                    .to_ascii_lowercase()
                    .contains(&draft.origin.to_ascii_lowercase())
                {
                    current.origin.push_str(" + ");
                    current.origin.push_str(&draft.origin);
                }
            }
        }
    }
    merged
}

fn to_candidate(draft: Draft) -> SourceCandidate {
    let quality = parse_quality(&draft.file_name);
    let magnet = draft.magnet_uri.unwrap_or_else(|| build_magnet(&draft.hash, &draft.file_name));
    SourceCandidate {
        id: match draft.file_index {
            Some(index) => format!("{}-{index}", draft.hash),
            None => draft.hash.clone(),
        },
        provider_id: "magnet".into(),
        provider_name: "免费磁力".into(),
        provider_glyph: "磁".into(),
        provider_color: "#D9772E".into(),
        file_name: draft.file_name,
        tags: quality.tags,
        size_text: format_bytes(draft.bytes),
        audio: quality.audio,
        subtitle: quality.subtitle,
        score: quality.score,
        seeders: Some(draft.seeders),
        info_hash: draft.hash,
        magnet_uri: magnet,
        file_index: draft.file_index,
        origin: draft.origin,
    }
}

fn build_magnet(hash: &str, display_name: &str) -> String {
    let mut result = format!(
        "magnet:?xt=urn:btih:{hash}&dn={}",
        urlencoding::encode(display_name)
    );
    for tracker in TRACKERS {
        result.push_str("&tr=");
        result.push_str(&urlencoding::encode(tracker));
    }
    result
}

fn format_bytes(bytes: i64) -> String {
    let kb = 1024.0;
    let mb = kb * 1024.0;
    let gb = mb * 1024.0;
    let tb = gb * 1024.0;
    let bytes = bytes as f64;
    if bytes >= tb {
        format!("{:.2} TB", bytes / tb)
    } else if bytes >= gb {
        format!("{:.1} GB", bytes / gb)
    } else if bytes >= mb {
        format!("{:.0} MB", bytes / mb)
    } else {
        format!("{:.0} KB", bytes / kb)
    }
}

struct Quality {
    score: i32,
    tags: Vec<String>,
    audio: String,
    subtitle: String,
}

fn parse_quality(name: &str) -> Quality {
    let lower = name.to_lowercase();
    let mut tags: Vec<String> = Vec::new();
    let mut score = 10;
    let mut add = |tag: &str| {
        if !tags.iter().any(|existing| existing == tag) {
            tags.push(tag.to_string());
        }
    };

    if let Some(resolution) = resolution_regex().find(&lower) {
        match resolution.as_str() {
            "2160p" | "4k" | "uhd" => {
                add("4K");
                score += 50;
            }
            "1440p" => {
                add("1440P");
                score += 42;
            }
            "1080p" => {
                add("1080P");
                score += 28;
            }
            "720p" => {
                add("720P");
                score += 16;
            }
            "480p" => {
                add("480P");
                score += 4;
            }
            _ => {}
        }
    }

    let dolby_vision = regex_word(&lower, "dv") || lower.contains("dolby vision") || lower.contains("dolby-vision");
    let hdr = regex_word(&lower, "hdr") || lower.contains("hdr10");
    if dolby_vision {
        add("杜比视界");
        score += 12;
    } else if lower.contains("hdr10+") {
        add("HDR10+");
        score += 8;
    } else if hdr {
        add("HDR");
        score += 5;
    }
    if lower.contains("remux") {
        add("REMUX");
        score += 12;
    }
    if lower.contains("bluray") || lower.contains("blu-ray") || lower.contains("bdrip") {
        add("蓝光");
        score += 4;
    } else if lower.contains("web-dl") || lower.contains("webdl") {
        add("WEB-DL");
        score += 2;
    } else if lower.contains("webrip") || lower.contains("web-rip") {
        add("WEBRip");
        score += 1;
    }
    if lower.contains("x265") || lower.contains("hevc") || lower.contains("h.265") {
        add("HEVC");
        score += 2;
    } else if lower.contains("x264") || lower.contains("h.264") || lower.contains("avc") {
        add("H.264");
    }
    // HDR is matched before HDR10+ only for the fallback; HDR10+ specific is
    // still accepted by the hdr flag above.

    let audio = parse_audio(&lower);
    let subtitle = if has_chinese_subtitle(&lower) {
        "含中文字幕".to_string()
    } else {
        "字幕未注明".to_string()
    };
    tags.truncate(6);
    Quality { score, tags, audio, subtitle }
}

fn regex_word(lower: &str, word: &str) -> bool {
    let pattern = format!(r"(?i)(?:^|[^a-z]){word}(?:[^a-z]|$)");
    Regex::new(&pattern)
        .map(|regex| regex.is_match(lower))
        .unwrap_or(false)
}

fn parse_audio(lower: &str) -> String {
    let mut codec = if lower.contains("truehd") {
        "TrueHD"
    } else if lower.contains("dts-hd ma") || lower.contains("dts-hd.ma") || lower.contains("dts-hd") {
        "DTS-HD"
    } else if lower.contains("dts") {
        "DTS"
    } else if lower.contains("ddp") || lower.contains("dd+") || lower.contains("eac3") || lower.contains("e-ac3") {
        "DDP"
    } else if lower.contains("ac3") || lower.contains("ac-3") {
        "AC3"
    } else if lower.contains("aac") {
        "AAC"
    } else if lower.contains("flac") {
        "FLAC"
    } else {
        return "音轨未注明".to_string();
    }
    .to_string();
    if lower.contains("atmos") {
        codec.push_str(" Atmos");
    }
    let channel_pattern = Regex::new(r"(?:^|[^0-9])([257]\.[01])(?:[^0-9]|$)").unwrap();
    if let Some(channel) = channel_pattern.captures(lower) {
        if let Some(value) = channel.get(1) {
            codec = format!("{codec} {}", value.as_str());
        }
    }
    codec
}

fn has_chinese_subtitle(lower: &str) -> bool {
    lower.contains("中字")
        || lower.contains("中英")
        || lower.contains("简中")
        || lower.contains("繁中")
        || lower.contains("双语")
        || regex_word(lower, "chs")
        || regex_word(lower, "cht")
}

// Silence an unused-import warning on some feature sets.
#[allow(dead_code)]
fn _ordering_marker(a: i32, b: i32) -> Ordering {
    b.cmp(&a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie() -> MediaItem {
        MediaItem {
            id: "tt0816692".into(),
            imdb_id: "tt0816692".into(),
            title: "星际穿越".into(),
            original_title: "Interstellar".into(),
            year: 2014,
            kind: "movie".into(),
            ..Default::default()
        }
    }

    #[test]
    fn quality_tags_and_score_work_for_chinese_and_english_names() {
        let quality = parse_quality("Interstellar.2014.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.Atmos.7.1.mkv");
        assert!(quality.tags.contains(&"4K".to_string()));
        assert!(quality.tags.contains(&"REMUX".to_string()));
        assert!(quality.tags.contains(&"HEVC".to_string()));
        assert!(quality.score > 80);
        assert_eq!(quality.audio, "TrueHD Atmos 7.1");
    }

    #[test]
    fn knaben_title_matching_checks_episode_and_year() {
        let show = MediaItem {
            id: "tt11280740".into(),
            imdb_id: "tt11280740".into(),
            title: "人生切割术".into(),
            original_title: "Severance".into(),
            year: 2022,
            kind: "series".into(),
            ..Default::default()
        };
        assert!(matches(&show, "Severance S01E02 1080p WEB-DL", 1, 2));
        assert!(!matches(&show, "Severance S01E03 1080p WEB-DL", 1, 2));
        assert!(matches(&movie(), "Interstellar 2014 1080p BluRay", 0, 0));
        assert!(!matches(&movie(), "Interstellar 2009 1080p BluRay", 0, 0));
    }

    #[test]
    fn merge_keeps_file_index_and_combines_origins() {
        let a = Draft {
            hash: "a".repeat(40), file_name: "A 1080p".into(), bytes: 1,
            seeders: 10, file_index: Some(1), magnet_uri: None, origin: "Torrentio".into(),
        };
        let mut b = a.clone();
        b.seeders = 20;
        b.origin = "Knaben".into();
        let merged = merge(vec![a, b]);
        let only = merged.values().next().unwrap();
        assert_eq!(only.seeders, 20);
        assert_eq!(only.origin, "Torrentio + Knaben");
        assert_eq!(merged.len(), 1);
    }

    #[test]
    #[ignore]
    fn live_probe_torrentio_and_knaben() {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent("NovaPlay-Windows-GPUI/0.1")
            .build()
            .unwrap();
        let settings = AppSettings::default();
        match search(&client, &movie(), 0, 0, &settings) {
            Ok(items) => {
                eprintln!("combined count={}", items.len());
                let knaben = items.iter().filter(|item| item.origin.contains("Knaben")).count();
                eprintln!("items mentioning Knaben={knaben}");
                for item in items.iter().take(8) {
                    eprintln!("  {} | {} | {:?} | {}", item.file_name, item.origin, item.seeders, item.metric_text());
                }
            }
            Err(error) => eprintln!("knaben-only ERROR: {error:#}"),
        }
    }
}
