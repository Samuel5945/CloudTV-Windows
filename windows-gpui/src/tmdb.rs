use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde_json::Value;

use crate::models::MediaItem;

const TMDB_BASE: &str = "https://tmdb.elfhosted.com/zh";

pub fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("CloudTV-Next/0.1")
        .build()
        .context("building HTTP client")
}

pub fn fetch_catalog(
    client: &reqwest::blocking::Client,
    kind: &str,
    catalog_id: &str,
    extra: Option<&str>,
) -> Result<Vec<MediaItem>> {
    let extra = extra.map(|value| format!("/{value}")).unwrap_or_default();
    let url = format!("{TMDB_BASE}/catalog/{kind}/{catalog_id}{extra}.json");
    let text = client
        .get(&url)
        .send()
        .with_context(|| format!("GET {url}"))?
        .error_for_status()
        .with_context(|| format!("GET {url}"))?
        .text()?;
    let value: Value = serde_json::from_str(&text).context("TMDB addon returned invalid JSON")?;
    Ok(parse_metas(&value, kind))
}

pub fn search(
    client: &reqwest::blocking::Client,
    query: &str,
    kind: Option<&str>,
) -> Result<Vec<MediaItem>> {
    let kinds: Vec<&str> = match kind {
        Some("movie") => vec!["movie"],
        Some("series") => vec!["series"],
        _ => vec!["movie", "series"],
    };
    let mut results = Vec::new();
    let mut last_error = None;
    for kind in kinds {
        let escaped = urlencoding::encode(query.trim());
        let url = format!("{TMDB_BASE}/catalog/{kind}/tmdb.search/search={escaped}.json");
        match client.get(&url).send() {
            Ok(response) => match response.error_for_status() {
                Ok(response) => match response.text() {
                    Ok(text) => match serde_json::from_str::<Value>(&text) {
                        Ok(value) => results.extend(parse_metas(&value, kind)),
                        Err(error) => last_error = Some(anyhow!(error).context("invalid TMDB JSON")),
                    },
                    Err(error) => last_error = Some(anyhow!(error)),
                },
                Err(error) => last_error = Some(anyhow!(error)),
            },
            Err(error) => last_error = Some(anyhow!(error)),
        }
    }

    if results.is_empty() {
        if let Some(error) = last_error {
            return Err(error);
        }
    }
    Ok(results)
}

fn parse_metas(value: &Value, fallback_kind: &str) -> Vec<MediaItem> {
    value
        .get("metas")
        .and_then(Value::as_array)
        .map(|metas| {
            metas
                .iter()
                .filter_map(|meta| parse_meta(meta, fallback_kind))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_meta(meta: &Value, fallback_kind: &str) -> Option<MediaItem> {
    let kind = text(meta, "type").unwrap_or_else(|| fallback_kind.to_string());
    let imdb_id = text(meta, "imdb_id").unwrap_or_default();
    let raw_id = text(meta, "id").unwrap_or_default();
    let tmdb_id = int(meta, "tmdb_id").unwrap_or(0);
    let title = text(meta, "name").unwrap_or_default();
    if title.is_empty() && imdb_id.is_empty() && raw_id.is_empty() {
        return None;
    }

    let id = if !imdb_id.is_empty() {
        imdb_id.clone()
    } else if !raw_id.is_empty() {
        raw_id
    } else {
        format!("tmdb:{tmdb_id}")
    };

    let genres = string_array(meta, "genres");
    let genres = if genres.is_empty() {
        string_array(meta, "genre")
    } else {
        genres
    };
    let cast = string_array(meta, "cast");
    let original = text(meta, "originalName").unwrap_or_else(|| title.clone());

    Some(MediaItem {
        id,
        imdb_id,
        title,
        original_title: original,
        year: parse_year(meta),
        kind,
        rating: text(meta, "imdbRating")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0.0),
        runtime: text(meta, "runtime").unwrap_or_default(),
        genres,
        overview: text(meta, "description").unwrap_or_default(),
        cast: cast.into_iter().take(4).collect(),
        directors: string_array(meta, "director").into_iter().take(3).collect(),
        poster_url: text(meta, "poster").unwrap_or_default(),
        backdrop_url: text(meta, "background").unwrap_or_default(),
        tmdb_id,
        is_online: true,
        accent: "#7DCCFF".to_string(),
        ..Default::default()
    })
}

/// Complete a TMDB catalog item with its detail metadata. The `tmdb.top` feed
/// omits `imdb_id` for many entries (e.g. `tmdb:1170608` / 沙丘3), which made
/// the Torrentio source search silently skip them. The per-item meta endpoint
/// returns the IMDb id; Cinemeta is then used to recover the English title
/// for Knaben's title matching.
pub fn fetch_details(
    client: &reqwest::blocking::Client,
    item: &MediaItem,
) -> Result<MediaItem> {
    let kind = if item.is_series() { "series" } else { "movie" };
    let id = if !item.id.trim().is_empty() {
        item.id.trim()
    } else if !item.imdb_id.trim().is_empty() {
        item.imdb_id.trim()
    } else {
        return Err(anyhow!("影片缺少 TMDB / IMDb id，无法补全详情。"));
    };
    let url = format!(
        "{TMDB_BASE}/meta/{kind}/{}.json",
        urlencoding::encode(id)
    );
    let value: Value = client
        .get(&url)
        .send()
        .with_context(|| format!("请求 TMDB 详情 {url}"))?
        .error_for_status()
        .with_context(|| format!("TMDB 详情 HTTP 错误 {url}"))?
        .json()
        .context("TMDB 详情返回无效 JSON")?;
    let meta = value
        .get("meta")
        .ok_or_else(|| anyhow!("TMDB 详情缺少 meta 字段"))?;
    let mut enriched = parse_meta(meta, kind).ok_or_else(|| anyhow!("TMDB 详情解析失败"))?;
    if enriched.imdb_id.trim().is_empty() {
        enriched.imdb_id = item.imdb_id.clone();
    }
    if enriched.tmdb_id == 0 {
        enriched.tmdb_id = item.tmdb_id;
    }
    if enriched.kind.trim().is_empty() {
        enriched.kind = item.kind.clone();
    }
    if enriched.title.trim().is_empty() {
        enriched.title = item.title.clone();
    }
    if enriched.year == 0 {
        enriched.year = item.year;
    }
    if enriched.rating == 0.0 {
        enriched.rating = item.rating;
    }
    if enriched.runtime.trim().is_empty() {
        enriched.runtime = item.runtime.clone();
    }
    if enriched.genres.is_empty() {
        enriched.genres = item.genres.clone();
    }
    if enriched.overview.trim().is_empty() {
        enriched.overview = item.overview.clone();
    }
    if enriched.poster_url.trim().is_empty() {
        enriched.poster_url = item.poster_url.clone();
    }
    if enriched.backdrop_url.trim().is_empty() {
        enriched.backdrop_url = item.backdrop_url.clone();
    }
    if enriched.original_title.trim().is_empty() || enriched.original_title == enriched.title {
        if !item.original_title.trim().is_empty() && item.original_title != item.title {
            enriched.original_title = item.original_title.clone();
        }
    }
    if enriched.imdb_id.trim().is_empty() && id.to_ascii_lowercase().starts_with("tt") {
        enriched.imdb_id = id.to_string();
    }
    if !enriched.imdb_id.trim().is_empty() {
        enriched.id = enriched.imdb_id.trim().to_string();
    }
    if enriched.original_title.trim().is_empty() || enriched.original_title == enriched.title {
        if enriched.imdb_id.to_ascii_lowercase().starts_with("tt") {
            if let Some(original) = fetch_cinemeta_name(client, kind, enriched.imdb_id.trim()) {
                enriched.original_title = original;
            }
        }
    }
    enriched.is_online = true;
    Ok(enriched)
}

fn fetch_cinemeta_name(
    client: &reqwest::blocking::Client,
    kind: &str,
    imdb_id: &str,
) -> Option<String> {
    let url = format!(
        "https://v3-cinemeta.strem.io/meta/{kind}/{}.json",
        urlencoding::encode(imdb_id)
    );
    let value: Value = client.get(&url).send().ok()?.error_for_status().ok()?.json().ok()?;
    value
        .get("meta")?
        .get("name")?
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

fn text(meta: &Value, key: &str) -> Option<String> {
    match meta.get(key)? {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

fn int(meta: &Value, key: &str) -> Option<i64> {
    match meta.get(key)? {
        Value::Number(value) => value.as_i64(),
        Value::String(value) => value.parse().ok(),
        _ => None,
    }
}

fn string_array(meta: &Value, key: &str) -> Vec<String> {
    meta.get(key)
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .filter(|value| !value.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_year(meta: &Value) -> i32 {
    let raw = text(meta, "year").or_else(|| text(meta, "releaseInfo"));
    raw.and_then(|value| value.get(0..4).and_then(|year| year.parse().ok()))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tmdb_addon_metas() {
        let value: Value = serde_json::from_str(
            r#"{"metas":[{
              "id":"tt0816692","type":"movie","name":"星际穿越","originalName":"Interstellar",
              "year":"2014","imdbRating":"8.7","runtime":"2h 49min","genres":["科幻","冒险"],
              "description":"一队探险者穿越虫洞…","poster":"https://img/x.jpg",
              "background":"https://img/b.jpg","tmdb_id":157336,"cast":["马修·麦康纳"]
            }]}"#,
        )
        .unwrap();
        let items = parse_metas(&value, "movie");
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.id, "tt0816692");
        assert_eq!(item.title, "星际穿越");
        assert_eq!(item.year, 2014);
        assert_eq!(item.rating, 8.7);
        assert_eq!(item.genres, vec!["科幻", "冒险"]);
        assert!(item.is_online);
        assert!(!item.is_series());
    }
}
