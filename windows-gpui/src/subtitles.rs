//! Online subtitles from the public Stremio OpenSubtitles v3 addon.
//! Ported from the C# OnlineSubtitleService.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::collections::HashSet;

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
    pub season: i32,
    pub episode: i32,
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
            season: entry
                .get("season")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32,
            episode: entry
                .get("episode")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32,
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

/// Rank OpenSubtitles matches for the file that is actually playing.
///
/// Language is the primary preference (Chinese, then English), and within
/// that pool results are sorted by release-name token overlap, resolution,
/// source type, year and release group. Wrong-season/episode candidates are
/// pushed down hard, while obvious ad/sample uploads are penalised.
pub fn rank_subtitles(
    results: &mut [OnlineSubtitle],
    video_file_name: &str,
    extra_titles: &[String],
    season: i32,
    episode: i32,
) {
    let mut video_tokens = release_tokens(video_file_name);
    for title in extra_titles {
        video_tokens.extend(release_tokens(title));
    }
    let video_compact = compact_text(video_file_name);
    let video_resolution = detect_resolution(&video_compact);
    let video_source = detect_source(&video_compact);
    let video_year = detect_year(&video_compact);
    let video_group = release_group(video_file_name);
    results.sort_by(|left, right| {
        let left_score = subtitle_score(
            left,
            &video_tokens,
            &video_compact,
            video_resolution,
            video_source,
            video_year,
            video_group.as_deref(),
            season,
            episode,
        );
        let right_score = subtitle_score(
            right,
            &video_tokens,
            &video_compact,
            video_resolution,
            video_source,
            video_year,
            video_group.as_deref(),
            season,
            episode,
        );
        right_score
            .cmp(&left_score)
            .then_with(|| subtitle_language_priority(left).cmp(&subtitle_language_priority(right)))
            .then_with(|| left.file_name.cmp(&right.file_name))
    });
}

pub fn subtitle_language_priority(subtitle: &OnlineSubtitle) -> i32 {
    match subtitle.language_label().as_str() {
        "中文" => 0,
        "English" => 1,
        _ => 2,
    }
}

fn subtitle_score(
    subtitle: &OnlineSubtitle,
    video_tokens: &HashSet<String>,
    video_compact: &str,
    video_resolution: Option<&'static str>,
    video_source: Option<&'static str>,
    video_year: Option<i32>,
    video_group: Option<&str>,
    season: i32,
    episode: i32,
) -> i32 {
    let mut score = match subtitle_language_priority(subtitle) {
        0 => 300,
        1 => 120,
        _ => 30,
    };
    let text = format!("{} {}", subtitle.release_name, subtitle.file_name);
    let sub_tokens = release_tokens(&text);
    let sub_compact = compact_text(&text);
    for token in sub_tokens.intersection(video_tokens) {
        score += match token.len() {
            length if length >= 4 && token.chars().all(|character| character.is_ascii_digit()) => 12,
            length if length >= 3 => 4,
            _ => 2,
        };
    }
    let sub_resolution = detect_resolution(&sub_compact);
    if let Some(resolution) = video_resolution {
        match sub_resolution {
            Some(candidate) if candidate == resolution => score += 30,
            Some(_) => score -= 30,
            None => {}
        }
    }
    let sub_source = detect_source(&sub_compact);
    if let Some(source) = video_source {
        match sub_source {
            Some(candidate) if candidate == source => score += 20,
            Some(_) => score -= 15,
            None => {}
        }
    }
    let sub_year = detect_year(&sub_compact);
    if let (Some(video_year), Some(sub_year)) = (video_year, sub_year) {
        if video_year == sub_year {
            score += 15;
        } else if (video_year - sub_year).abs() > 1 {
            score -= 20;
        }
    }
    if let (Some(video_group), Some(group)) = (video_group, release_group(&text)) {
        if video_group == group {
            score += 25;
        }
    }
    for noise in ["1xbet", "ads", "sample", "trailer"] {
        if sub_compact.contains(noise) && !video_compact.contains(noise) {
            score -= 60;
        }
    }
    if season > 0 && episode > 0 {
        let marker = format!("s{:02}e{:02}", season, episode);
        if subtitle.season > 0 || subtitle.episode > 0 {
            if subtitle.season == season && subtitle.episode == episode {
                score += 25;
            } else {
                score -= 250;
            }
        } else if sub_compact.contains(&marker) {
            score += 25;
        } else if has_episode_marker(&sub_compact) {
            score -= 150;
        }
    }
    if subtitle.fps > 0.0 {
        score += 2;
    }
    score
}

fn compact_text(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn release_tokens(text: &str) -> HashSet<String> {
    let lower = text.to_lowercase();
    lower
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| token.len() >= 2 && !IGNORED_RELEASE_TOKENS.contains(token))
        .map(str::to_string)
        .collect()
}

const IGNORED_RELEASE_TOKENS: &[&str] = &[
    "the", "and", "for", "with", "from", "movie", "film", "mkv", "mp4", "avi", "web", "dl",
    "webdl", "webrip", "bluray", "brrip", "bdrip", "remux", "hdtv", "x264", "x265", "h264",
    "h265", "hevc", "aac", "dts", "ddp", "1080p", "2160p", "720p", "480p", "4k", "chs", "cht",
    "eng", "zho", "chi",
];

fn detect_resolution(compact: &str) -> Option<&'static str> {
    if compact.contains("2160p") || compact.contains("4k") {
        Some("2160p")
    } else if compact.contains("1080p") {
        Some("1080p")
    } else if compact.contains("720p") {
        Some("720p")
    } else if compact.contains("480p") {
        Some("480p")
    } else {
        None
    }
}

fn detect_source(compact: &str) -> Option<&'static str> {
    if compact.contains("remux") {
        Some("remux")
    } else if compact.contains("bluray") || compact.contains("bdrip") || compact.contains("brrip") {
        Some("bluray")
    } else if compact.contains("webdl") || compact.contains("webrip") {
        Some("web")
    } else if compact.contains("hdtv") {
        Some("hdtv")
    } else if compact.contains("camrip") || compact.contains("hdcam") || compact.contains("cam") {
        Some("cam")
    } else if compact.contains("dvdrip") {
        Some("dvd")
    } else {
        None
    }
}

fn detect_year(compact: &str) -> Option<i32> {
    compact
        .as_bytes()
        .windows(4)
        .filter(|window| window.iter().all(u8::is_ascii_digit))
        .filter_map(|window| std::str::from_utf8(window).ok()?.parse::<i32>().ok())
        .find(|year| (1900..=2100).contains(year))
}

fn release_group(text: &str) -> Option<String> {
    let stem = Path::new(text)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(text);
    let suffix = stem.rsplit_once('-')?.1;
    let group: String = suffix.chars().filter(|character| character.is_alphanumeric()).collect();
    let lower = group.to_lowercase();
    if lower.len() < 4
        || lower.len() > 40
        || ["1080", "720", "2160", "x264", "x265", "hevc", "web", "hdr"]
            .iter()
            .any(|token| lower.contains(token))
    {
        None
    } else {
        Some(lower)
    }
}

fn has_episode_marker(compact: &str) -> bool {
    let bytes = compact.as_bytes();
    bytes.windows(5).any(|window| {
        window[0] == b's'
            && window[1].is_ascii_digit()
            && window[2].is_ascii_digit()
            && window[3] == b'e'
            && window[4].is_ascii_digit()
    })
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
        .user_agent("NovaPlay-Next/0.1")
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

    #[test]
    #[ignore]
    fn live_probe_ranked_subtitles_for_dune() {
        let item = MediaItem {
            id: "tt31378509".into(),
            imdb_id: "tt31378509".into(),
            title: "沙丘3".into(),
            original_title: "Dune: Part Three".into(),
            kind: "movie".into(),
            ..Default::default()
        };
        let mut results = search(&item, 0, 0).expect("subtitle search failed");
        rank_subtitles(
            &mut results,
            "Dune.Part.Three.2026.1080p.CAM.EN-OnlyFlix",
            &[item.title.clone(), item.original_title.clone()],
            0,
            0,
        );
        eprintln!("ranked subtitle results={}", results.len());
        for subtitle in results.iter().take(5) {
            eprintln!("  {}", subtitle.display_text());
        }
        assert!(!results.is_empty());
    }

    fn subtitle(
        language: &str,
        file_name: &str,
        release_name: &str,
        season: i32,
        episode: i32,
    ) -> OnlineSubtitle {
        OnlineSubtitle {
            id: file_name.to_string(),
            url: format!("https://example.invalid/{file_name}"),
            language: language.to_string(),
            file_name: file_name.to_string(),
            release_name: release_name.to_string(),
            encoding: String::new(),
            fps: 0.0,
            season,
            episode,
        }
    }

    #[test]
    fn ranking_prefers_chinese_and_matching_release() {
        let mut results = vec![
            subtitle(
                "eng",
                "Dune.Part.Three.2026.1080p.CAMRip.ENG.V.2.ass",
                "Dune.Part.Three.2026.1080p.CAMRip.ENG.V.2",
                0,
                0,
            ),
            subtitle(
                "zho",
                "Dune.Part.Three.2026.1080p.CAMRip.chs.srt",
                "Dune.Part.Three.2026.1080p.CAMRip",
                0,
                0,
            ),
            subtitle(
                "zho",
                "Dune.Part.Three.2026.2160p.BluRay.chs.srt",
                "",
                0,
                0,
            ),
            subtitle(
                "zho",
                "Some.Other.Movie.2026.1080p.CAMRip.chs.srt",
                "",
                0,
                0,
            ),
        ];
        rank_subtitles(
            &mut results,
            "Dune.Part.Three.2026.1080p.CAM.EN-OnlyFlix",
            &[],
            0,
            0,
        );
        assert_eq!(
            results[0].file_name,
            "Dune.Part.Three.2026.1080p.CAMRip.chs.srt"
        );
    }

    #[test]
    fn ranking_prefers_correct_episode_and_penalises_ads() {
        let mut series = vec![
            subtitle("zho", "Show.S01E01.1080p.WEB-DL.chs.srt", "", 1, 1),
            subtitle("zho", "Show.S01E02.1080p.WEB-DL.chs.srt", "", 1, 2),
        ];
        rank_subtitles(
            &mut series,
            "Show.S01E02.1080p.WEB-DL.mkv",
            &[],
            1,
            2,
        );
        assert_eq!(series[0].file_name, "Show.S01E02.1080p.WEB-DL.chs.srt");

        let mut english = vec![
            subtitle(
                "eng",
                "NO.1XBET.ADS.Interstellar.2014.1080p.BrRip.x264.YIFY.srt",
                "",
                0,
                0,
            ),
            subtitle(
                "eng",
                "Interstellar.2014.1080p.BrRip.x264.YIFY.srt",
                "",
                0,
                0,
            ),
        ];
        rank_subtitles(
            &mut english,
            "Interstellar.2014.1080p.BluRay.x264.YIFY.mp4",
            &["Interstellar".to_string()],
            0,
            0,
        );
        assert!(!english[0].file_name.contains("1XBET"));
    }
}
