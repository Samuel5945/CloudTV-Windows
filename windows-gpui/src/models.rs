use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub hardware_decoding: bool,
    pub auto_align_subtitles: bool,
    pub auto_play: bool,
    pub enable_torrentio: bool,
    pub enable_knaben: bool,
    pub search_quark_shares: bool,
    pub search_baidu_shares: bool,
    pub playback_speed: f64,
    pub playback_volume: f64,
    pub prefer_cloud_sources: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hardware_decoding: true,
            auto_align_subtitles: true,
            auto_play: true,
            enable_torrentio: true,
            enable_knaben: true,
            search_quark_shares: true,
            search_baidu_shares: true,
            playback_speed: 1.0,
            playback_volume: 80.0,
            prefer_cloud_sources: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct HistoryRecord {
    pub media_id: String,
    pub title: String,
    pub source_id: String,
    pub source_label: String,
    pub provider_name: String,
    pub size_text: String,
    pub season: i32,
    pub episode: i32,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub watched_at: String,
}

impl Default for HistoryRecord {
    fn default() -> Self {
        Self {
            media_id: String::new(),
            title: String::new(),
            source_id: String::new(),
            source_label: String::new(),
            provider_name: String::new(),
            size_text: String::new(),
            season: 0,
            episode: 0,
            position_seconds: 0.0,
            duration_seconds: 0.0,
            watched_at: chrono::Local::now().to_rfc3339(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppState {
    pub schema_version: u32,
    pub favorites: Vec<String>,
    pub favorite_titles: HashMap<String, String>,
    pub history: Vec<HistoryRecord>,
    pub settings: AppSettings,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            schema_version: 1,
            favorites: Vec::new(),
            favorite_titles: HashMap::new(),
            history: Vec::new(),
            settings: AppSettings::default(),
        }
    }
}

/// A TMDB/online catalogue item. Field names match the C# `state.json` /
/// catalogue JSON so migrated data and addon payloads deserialize directly.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct MediaItem {
    pub id: String,
    pub imdb_id: String,
    pub title: String,
    pub original_title: String,
    pub year: i32,
    pub kind: String,
    pub rating: f64,
    pub runtime: String,
    pub genres: Vec<String>,
    pub overview: String,
    pub cast: Vec<String>,
    pub accent: String,
    pub featured: bool,
    pub highlight: String,
    pub season_count: i32,
    pub directors: Vec<String>,
    pub poster_url: String,
    pub backdrop_url: String,
    pub tmdb_id: i64,
    pub is_online: bool,
}

impl MediaItem {
    pub fn is_series(&self) -> bool {
        self.kind == "series"
    }

    pub fn kind_label(&self) -> &'static str {
        if self.is_series() { "剧集" } else { "电影" }
    }

    pub fn genre_line(&self) -> String {
        self.genres.join(" / ")
    }

    pub fn card_meta(&self) -> String {
        if self.genres.is_empty() {
            self.year.to_string()
        } else {
            format!("{} · {}", self.year, self.genre_line())
        }
    }

    pub fn meta_line(&self) -> String {
        let mut parts = vec![self.year.to_string(), self.kind_label().to_string()];
        if !self.runtime.is_empty() {
            parts.push(self.runtime.clone());
        }
        if !self.genres.is_empty() {
            parts.push(self.genre_line());
        }
        parts.join(" · ")
    }
}

/// A torrent candidate. Cloud-share candidates will use the same shape with a
/// provider other than `magnet`; the UI sorts cloud/direct candidates before
/// magnet ones.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SourceCandidate {
    pub id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub provider_glyph: String,
    pub provider_color: String,
    pub file_name: String,
    pub tags: Vec<String>,
    pub size_text: String,
    pub audio: String,
    pub subtitle: String,
    pub score: i32,
    pub seeders: Option<i32>,
    pub info_hash: String,
    pub magnet_uri: String,
    pub file_index: Option<i32>,
    pub origin: String,
}

impl SourceCandidate {
    pub fn is_cloud(&self) -> bool {
        self.provider_id != "magnet"
    }

    pub fn metric_text(&self) -> String {
        match self.seeders {
            Some(seeders) => format!("{seeders} 做种"),
            None => format!("画质 {}", self.score),
        }
    }

    pub fn source_label(&self) -> String {
        let tags = if self.tags.is_empty() {
            "视频".to_string()
        } else {
            self.tags.iter().take(3).cloned().collect::<Vec<_>>().join(" ")
        };
        format!("{tags} · {}", self.size_text)
    }

    pub fn detail_line(&self) -> String {
        format!("{}  ·  {}  ·  {}", self.size_text, self.audio, self.subtitle)
    }
}
