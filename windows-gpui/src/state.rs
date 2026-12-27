use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::models::{AppState, HistoryRecord};

/// Default per-user data root for NovaPlay.
/// `NOVAPLAY_DATA_ROOT` is an explicit override for portable builds/tests.
pub fn default_data_root() -> PathBuf {
    if let Ok(root) = std::env::var("NOVAPLAY_DATA_ROOT") {
        if !root.trim().is_empty() {
            return PathBuf::from(root);
        }
    }

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            let root = PathBuf::from(&local).join("NovaPlay");
            migrate_legacy_data(&root, &PathBuf::from(local).join("CloudTV"));
            return root;
        }
    }

    PathBuf::from("profile")
}

/// Import the user's previous state, DPAPI sessions and small caches the first
/// time the renamed app runs. The old data folder is left untouched so an
/// older installed client keeps working.
fn migrate_legacy_data(root: &Path, legacy: &Path) {
    if root.join("state.json").is_file() || root.join("cloud-session.json").is_file() {
        return;
    }
    if !legacy.join("state.json").is_file() && !legacy.join("cloud-session.json").is_file() {
        return;
    }
    let _ = fs::create_dir_all(root);
    for name in [
        "state.json",
        "state.json.bak",
        "cloud-session.json",
        "online-cache.json",
    ] {
        let source = legacy.join(name);
        if source.is_file() {
            let _ = fs::copy(&source, root.join(name));
        }
    }
    for name in ["poster-cache", "subtitles"] {
        copy_directory_if_present(&legacy.join(name), &root.join(name));
    }
}

fn copy_directory_if_present(source: &Path, destination: &Path) {
    let Ok(entries) = fs::read_dir(source) else {
        return;
    };
    let _ = fs::create_dir_all(destination);
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let target = destination.join(entry.file_name());
        if file_type.is_dir() {
            copy_directory_if_present(&entry.path(), &target);
        } else if file_type.is_file() {
            let _ = fs::copy(entry.path(), target);
        }
    }
}

pub struct StateStore {
    pub root: PathBuf,
    pub state: AppState,
}

impl StateStore {
    pub fn open(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let state = load_state(&root);
        Self { root, state }
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn backup_file(&self) -> PathBuf {
        self.root.join("state.json.bak")
    }

    pub fn save(&self) -> io::Result<()> {
        save_state(&self.root, &self.state)
    }

    pub fn toggle_favorite(&mut self, id: &str) -> bool {
        if let Some(index) = self
            .state
            .favorites
            .iter()
            .position(|favorite| favorite.eq_ignore_ascii_case(id))
        {
            self.state.favorites.remove(index);
            self.state
                .favorite_titles
                .retain(|key, _| !key.eq_ignore_ascii_case(id));
            let _ = self.save();
            false
        } else {
            self.state.favorites.insert(0, id.to_string());
            let _ = self.save();
            true
        }
    }

    pub fn toggle_favorite_with_title(&mut self, id: &str, title: &str) -> bool {
        let on = self.toggle_favorite(id);
        if on {
            self.state
                .favorite_titles
                .insert(id.to_string(), title.trim().to_string());
            let _ = self.save();
        }
        on
    }

    pub fn is_favorite(&self, id: &str) -> bool {
        self.state
            .favorites
            .iter()
            .any(|favorite| favorite.eq_ignore_ascii_case(id))
    }

    pub fn record_playback(&mut self, entry: HistoryRecord) {
        // One row per episode: watching S01E02 must not erase S01E01's place.
        self.state.history.retain(|record| {
            !(record.media_id.eq_ignore_ascii_case(&entry.media_id)
                && record.season == entry.season
                && record.episode == entry.episode)
        });
        self.state.history.insert(0, entry);
        self.state.history.truncate(30);
        let _ = self.save();
    }

    pub fn update_playback_progress(
        &mut self,
        media_id: &str,
        season: i32,
        episode: i32,
        position: f64,
        duration: f64,
    ) -> bool {
        let Some(record) = self.state.history.iter_mut().find(|record| {
            record.media_id.eq_ignore_ascii_case(media_id)
                && record.season == season
                && record.episode == episode
        }) else {
            return false;
        };

        if (record.position_seconds - position).abs() < 0.2
            && (record.duration_seconds - duration).abs() < 0.2
        {
            return false;
        }

        record.position_seconds = position;
        record.duration_seconds = duration;
        let _ = self.save();
        true
    }

    pub fn clear_history(&mut self) {
        self.state.history.clear();
        let _ = self.save();
    }
}

fn load_state(root: &Path) -> AppState {
    let primary = root.join("state.json");
    let backup = root.join("state.json.bak");

    if let Ok(text) = fs::read_to_string(&primary) {
        match serde_json::from_str::<AppState>(&text) {
            Ok(mut state) => {
                normalize(&mut state);
                return state;
            }
            Err(error) => log::warn!("state.json parse failed: {error}"),
        }
    }

    if let Ok(text) = fs::read_to_string(&backup) {
        match serde_json::from_str::<AppState>(&text) {
            Ok(mut state) => {
                log::warn!("state.json was unusable; recovered from state.json.bak");
                normalize(&mut state);
                return state;
            }
            Err(error) => log::warn!("state.json.bak parse failed: {error}"),
        }
    }

    AppState::default()
}

fn normalize(state: &mut AppState) {
    if state.schema_version == 0 {
        state.schema_version = 1;
    }
}

fn save_state(root: &Path, state: &AppState) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let json = serde_json::to_string_pretty(state)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let temp = root.join("state.json.tmp");
    let primary = root.join("state.json");
    let backup = root.join("state.json.bak");
    fs::write(&temp, json.as_bytes())?;
    if primary.exists() {
        let _ = fs::copy(&primary, &backup);
    }
    match fs::rename(&temp, &primary) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Some Windows setups deny rename-over-existing (including when
            // another reader briefly holds the file). Fall back to writing the
            // primary file directly instead of losing this save.
            match fs::write(&primary, json.as_bytes()) {
                Ok(()) => {
                    let _ = fs::remove_file(&temp);
                    Ok(())
                }
                Err(error) => {
                    let _ = fs::remove_file(&temp);
                    Err(error)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn history(media: &str, season: i32, episode: i32, position: f64) -> HistoryRecord {
        HistoryRecord {
            media_id: media.into(),
            season,
            episode,
            position_seconds: position,
            watched_at: "2026-12-26T20:00:00+08:00".into(),
            ..Default::default()
        }
    }

    #[test]
    fn history_is_per_episode_and_round_trips() {
        let root = test_root("history");
        let mut store = StateStore::open(&root);
        store.toggle_favorite("interstellar");
        store.record_playback(history("severance", 1, 1, 11.0));
        store.record_playback(history("severance", 1, 2, 22.0));

        assert_eq!(store.state.history.len(), 2);
        let reloaded = StateStore::open(&root);
        assert!(reloaded.is_favorite("interstellar"));
        assert_eq!(reloaded.state.history.len(), 2);
        assert_eq!(
            reloaded
                .state
                .history
                .iter()
                .find(|record| record.episode == 1)
                .unwrap()
                .position_seconds,
            11.0
        );
    }

    #[test]
    fn favorites_keep_display_title_and_history_title_round_trips() {
        let root = test_root("favorite-title");
        let mut store = StateStore::open(&root);
        assert!(store.toggle_favorite_with_title("tmdb:771", "小鬼当家"));
        assert_eq!(
            store.state.favorite_titles.get("tmdb:771").map(String::as_str),
            Some("小鬼当家")
        );
        let mut record = history("tt31378509", 0, 0, 12.0);
        record.title = "沙丘3".into();
        store.record_playback(record);
        let reloaded = StateStore::open(&root);
        assert_eq!(
            reloaded.state.favorite_titles.get("tmdb:771").map(String::as_str),
            Some("小鬼当家")
        );
        assert_eq!(reloaded.state.history[0].title, "沙丘3");
        let mut store = reloaded;
        assert!(!store.toggle_favorite_with_title("tmdb:771", "小鬼当家"));
        assert!(store.state.favorite_titles.is_empty());
    }

    #[test]
    fn csharp_state_with_defaults_deserializes() {
        let root = test_root("csharp-state");
        let json = r#"{
          "schemaVersion": 1,
          "favorites": ["tt0816692"],
          "history": [{
            "mediaId":"tt0816692","sourceId":"x","sourceLabel":"1080P","providerName":"免费磁力",
            "sizeText":"3.1 GB","season":0,"episode":0,"positionSeconds":373,
            "durationSeconds":9807.8,"watchedAt":"2026-12-26T18:29:18.7219889+08:00"
          }],
          "settings": {"hardwareDecoding": false, "playbackVolume": 35}
        }"#;
        fs::write(root.join("state.json"), json).unwrap();
        let store = StateStore::open(&root);
        assert!(store.is_favorite("tt0816692"));
        assert_eq!(store.state.history.len(), 1);
        assert!(!store.state.settings.hardware_decoding);
        assert_eq!(store.state.settings.playback_volume, 35.0);
        // unspecified settings fall back to the defaults
        assert!(store.state.settings.auto_play);
        assert!(store.state.settings.enable_torrentio);
    }

    #[test]
    fn corrupt_primary_recovers_from_backup() {
        let root = test_root("backup");
        let mut store = StateStore::open(&root);
        store.toggle_favorite("interstellar");
        store.state.settings.playback_volume = 42.0;
        store.save().unwrap();
        // First save creates state.json; a second save also creates the backup.
        store.save().unwrap();
        fs::write(root.join("state.json"), "{ broken").unwrap();

        let recovered = StateStore::open(&root);
        assert!(recovered.is_favorite("interstellar"));
        assert_eq!(recovered.state.settings.playback_volume, 42.0);
    }
}
