//! Cache accounting and cleanup for CloudTV Next.
//!
//! Magnet streaming data is disposable and can be many gigabytes per movie, so
//! it is deleted when a playback session ends and stale directories are
//! cleared at startup. Posters/subtitles are kept as an LRU-ish cache with
//! hard size/file limits, and WebView2's transient cache folders are cleared
//! without touching cookies/local storage. User data (state, sessions, mpv,
//! legacy CloudTV folders) is never touched.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const POSTER_MAX_BYTES: u64 = 128 * 1024 * 1024;
const POSTER_MAX_FILES: usize = 160;
const SUBTITLE_MAX_BYTES: u64 = 64 * 1024 * 1024;
const SUBTITLE_MAX_FILES: usize = 400;

#[derive(Clone, Debug, Default)]
pub struct CacheUsage {
    pub posters: u64,
    pub subtitles: u64,
    pub webview: u64,
    pub torrent: u64,
}

impl CacheUsage {
    pub fn total(&self) -> u64 {
        self.posters
            .saturating_add(self.subtitles)
            .saturating_add(self.webview)
            .saturating_add(self.torrent)
    }
}

#[derive(Clone, Debug, Default)]
pub struct CleanupReport {
    pub bytes_freed: u64,
    pub files_removed: usize,
}

impl CleanupReport {
    fn merge(&mut self, other: CleanupReport) {
        self.bytes_freed = self.bytes_freed.saturating_add(other.bytes_freed);
        self.files_removed = self.files_removed.saturating_add(other.files_removed);
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn usage(root: &Path) -> CacheUsage {
    CacheUsage {
        posters: dir_size(&root.join("poster-cache")),
        subtitles: dir_size(&root.join("subtitles")),
        webview: dir_size(&root.join("webview2-next")),
        torrent: dir_size(&root.join("torrent-cache")),
    }
}

/// Startup cleanup: stale magnet downloads from an earlier run, plus bounded
/// poster/subtitle caches and WebView2's transient cache folders.
pub fn cleanup_startup(root: &Path) -> CleanupReport {
    let mut report = clear_directory(&root.join("torrent-cache"));
    report.merge(prune_directory(
        &root.join("poster-cache"),
        POSTER_MAX_BYTES,
        POSTER_MAX_FILES,
    ));
    report.merge(prune_directory(
        &root.join("subtitles"),
        SUBTITLE_MAX_BYTES,
        SUBTITLE_MAX_FILES,
    ));
    report.merge(compact_webview_caches(root));
    report
}

/// User-requested cleanup from Settings. Caller must ensure a torrent is not
/// actively playing (its cache is in use).
pub fn cleanup_manual(root: &Path) -> CleanupReport {
    let mut report = clear_directory(&root.join("torrent-cache"));
    report.merge(clear_directory(&root.join("poster-cache")));
    report.merge(clear_directory(&root.join("subtitles")));
    report.merge(compact_webview_caches(root));
    report
}

fn dir_size(path: &Path) -> u64 {
    let mut files = Vec::new();
    collect_files(path, &mut files);
    files.iter().map(|(_, size, _)| *size).sum()
}

fn collect_files(path: &Path, out: &mut Vec<(PathBuf, u64, u64)>) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            collect_files(&entry.path(), out);
        } else if metadata.is_file() {
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            out.push((entry.path(), metadata.len(), modified));
        }
    }
}

fn prune_directory(directory: &Path, max_bytes: u64, max_files: usize) -> CleanupReport {
    let mut files = Vec::new();
    collect_files(directory, &mut files);
    // Keep the newest files first; remove anything over either hard limit.
    files.sort_by(|left, right| right.2.cmp(&left.2));
    let mut kept_bytes = 0u64;
    let mut report = CleanupReport::default();
    for (index, (path, size, _)) in files.into_iter().enumerate() {
        if index < max_files && kept_bytes.saturating_add(size) <= max_bytes {
            kept_bytes += size;
        } else if fs::remove_file(&path).is_ok() {
            report.bytes_freed = report.bytes_freed.saturating_add(size);
            report.files_removed += 1;
        }
    }
    report
}

fn clear_directory(directory: &Path) -> CleanupReport {
    let before = dir_size(directory);
    let mut files = Vec::new();
    collect_files(directory, &mut files);
    if directory.is_dir() {
        let _ = fs::remove_dir_all(directory);
    }
    let after = dir_size(directory);
    let mut after_files = Vec::new();
    collect_files(directory, &mut after_files);
    CleanupReport {
        bytes_freed: before.saturating_sub(after),
        files_removed: files.len().saturating_sub(after_files.len()),
    }
}

/// Clear only transient WebView2 caches; cookies/local storage/profile files
/// remain so the cloud login window stays signed in.
fn compact_webview_caches(root: &Path) -> CleanupReport {
    let webview = root.join("webview2-next").join("EBWebView");
    let default = webview.join("Default");
    let mut directories = vec![
        webview.join("ShaderCache"),
        webview.join("GPUPersistentCache"),
        webview.join("GrShaderCache"),
        webview.join("GraphiteDawnCache"),
        webview.join("DawnCache"),
    ];
    for name in [
        "Cache",
        "Code Cache",
        "GPUCache",
        "DawnGraphiteCache",
        "DawnWebGPUCache",
        "Shared Dictionary",
    ] {
        directories.push(default.join(name));
    }
    directories.push(default.join("Service Worker").join("CacheStorage"));
    let mut report = CleanupReport::default();
    for directory in directories {
        report.merge(clear_directory(&directory));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_removes_caches_but_preserves_user_data_and_legacy_folders() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join(format!("cache-cleanup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for directory in [
            "poster-cache",
            "subtitles",
            "torrent-cache/session-1",
            "webview2-next/EBWebView/Default/Cache",
            "webview2-next/EBWebView/Default/Network",
            "torrents/legacy",
            "webview2/legacy",
        ] {
            fs::create_dir_all(root.join(directory)).unwrap();
        }
        fs::write(root.join("poster-cache").join("poster.jpg"), vec![1u8; 2048]).unwrap();
        fs::write(root.join("subtitles").join("a.srt"), b"1\n").unwrap();
        fs::write(
            root.join("torrent-cache").join("session-1").join("video.mp4"),
            vec![2u8; 4096],
        )
        .unwrap();
        fs::write(
            root.join("webview2-next/EBWebView/Default/Cache").join("entry"),
            vec![3u8; 1024],
        )
        .unwrap();
        fs::write(
            root.join("webview2-next/EBWebView/Default/Network/Cookies"),
            b"cookie",
        )
        .unwrap();
        fs::write(root.join("state.json"), b"{}").unwrap();
        fs::write(root.join("cloud-session.json"), b"{}").unwrap();
        fs::write(root.join("torrents/legacy/keep.bin"), b"legacy").unwrap();
        fs::write(root.join("webview2/legacy/keep.bin"), b"legacy").unwrap();

        let report = cleanup_manual(&root);
        assert!(report.bytes_freed >= 7168);
        assert!(report.files_removed >= 4);
        assert!(!root.join("poster-cache").exists());
        assert!(!root.join("subtitles").exists());
        assert!(!root.join("torrent-cache").exists());
        assert!(!root.join("webview2-next/EBWebView/Default/Cache").exists());
        assert!(root.join("webview2-next/EBWebView/Default/Network/Cookies").is_file());
        assert!(root.join("state.json").is_file());
        assert!(root.join("cloud-session.json").is_file());
        assert!(root.join("torrents/legacy/keep.bin").is_file());
        assert!(root.join("webview2/legacy/keep.bin").is_file());
        let _ = fs::remove_dir_all(&root);
    }
}
