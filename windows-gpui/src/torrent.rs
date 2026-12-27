//! Magnet fallback playback backed by the in-process Rust `librqbit` engine.
//! The engine runs on its own Tokio runtime thread and exposes librqbit's
//! localhost HTTP API; its `/torrents/{id}/stream/{file}` endpoint supports
//! Range requests, so mpv can seek while pieces are still downloading.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use librqbit::http_api::{HttpApi, HttpApiOptions};
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, Api, DhtSessionConfig, Session,
    SessionOptions, ListenerOptions,
};
use librqbit_dualstack_sockets::{BindOpts, TcpListener};

#[derive(Clone, Debug, Default)]
pub struct TorrentStatus {
    pub stage: String,
    pub error: Option<String>,
    pub url: Option<String>,
    pub file_name: String,
    pub progress_bytes: u64,
    pub total_bytes: u64,
    pub finished: bool,
}

impl TorrentStatus {
    pub fn progress_percent(&self) -> f64 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.progress_bytes as f64 / self.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
        }
    }
}

/// Owns one background magnet session. Dropping it asks the worker to stop;
/// the worker cancels the session, aborts the localhost server and drops its
/// Tokio runtime without blocking the GPUI thread.
pub struct TorrentPlayback {
    status: Arc<Mutex<TorrentStatus>>,
    stop: Arc<AtomicBool>,
}

impl TorrentPlayback {
    pub fn start(
        magnet: String,
        file_index: Option<i32>,
        cache_root: PathBuf,
    ) -> Result<Self> {
        std::fs::create_dir_all(&cache_root)
            .with_context(|| format!("创建磁力缓存目录失败：{}", cache_root.display()))?;
        let status = Arc::new(Mutex::new(TorrentStatus {
            stage: "正在启动磁力引擎（librqbit）…".to_string(),
            ..Default::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_status = status.clone();
        let worker_stop = stop.clone();
        thread::Builder::new()
            .name("novaplay-magnet".to_string())
            .spawn(move || {
                if let Err(error) = run_engine(
                    magnet,
                    file_index.map(|index| index.max(0) as usize),
                    cache_root,
                    worker_status.clone(),
                    worker_stop,
                ) {
                    set_error(&worker_status, format!("{error:#}"));
                }
            })
            .context("启动磁力线程失败")?;
        Ok(Self { status, stop })
    }

    pub fn status(&self) -> TorrentStatus {
        self.status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_default()
    }
}

impl Drop for TorrentPlayback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn set_stage(status: &Arc<Mutex<TorrentStatus>>, stage: impl Into<String>) {
    if let Ok(mut snapshot) = status.lock() {
        snapshot.stage = stage.into();
    }
}

fn set_error(status: &Arc<Mutex<TorrentStatus>>, error: String) {
    if let Ok(mut snapshot) = status.lock() {
        snapshot.error = Some(error);
    }
}

fn run_engine(
    magnet: String,
    file_hint: Option<usize>,
    cache_root: PathBuf,
    status: Arc<Mutex<TorrentStatus>>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    let cleanup_root = cache_root.clone();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("novaplay-rqbit")
        .build()
        .context("创建磁力运行时失败")?;

    let result = runtime.block_on(async move {
        let session = tokio::time::timeout(
            Duration::from_secs(25),
            Session::new_with_opts(
                cache_root.clone(),
                SessionOptions {
                    dht: Some(DhtSessionConfig {
                        // Keep DHT state in memory: the default persistence
                        // folder under %LOCALAPPDATA%\rqbit may be unwritable
                        // under this app's sandbox.
                        persistence: None,
                        ..Default::default()
                    }),
                    listen: Some(ListenerOptions::default()),
                    ..Default::default()
                },
            ),
        )
        .await
        .context("初始化磁力会话超时")??;

        let api = Api::new(session.clone(), None, None);
        let listener = TcpListener::bind_tcp(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            BindOpts::default(),
        )
        .context("绑定本地播放端口")?;
        let address = listener.bind_addr();
        let http = HttpApi::new(
            api,
            Some(HttpApiOptions {
                read_only: true,
                ..Default::default()
            }),
        );
        let server = tokio::spawn(async move {
            let _ = http.make_http_api_and_run(listener, None).await;
        });

        set_stage(&status, "正在从 DHT / Tracker 获取种子元数据…");
        let list_response = tokio::time::timeout(
            Duration::from_secs(60),
            session.add_torrent(
                AddTorrent::from_url(magnet),
                Some(AddTorrentOptions {
                    list_only: true,
                    ..Default::default()
                }),
            ),
        )
        .await
        .context("获取种子元数据超时（公网磁力可能缺少做种者）")??;

        let list = match list_response {
            AddTorrentResponse::ListOnly(list) => list,
            AddTorrentResponse::AlreadyManaged(_, _) | AddTorrentResponse::Added(_, _) => {
                return Err(anyhow!("磁力会话意外提前启动了下载"));
            }
        };

        let files: Vec<(usize, String, u64)> = list
            .info
            .iter_file_details()
            .enumerate()
            .map(|(index, file)| {
                (
                    index,
                    file.filename.to_pathbuf().to_string_lossy().to_string(),
                    file.len,
                )
            })
            .collect();

        let chosen = file_hint
            .filter(|index| files.iter().any(|(candidate, _, _)| candidate == index))
            .or_else(|| {
                files
                    .iter()
                    .filter(|(_, name, _)| is_video_name(name))
                    .max_by_key(|(_, _, len)| *len)
                    .map(|(index, _, _)| *index)
            })
            .or_else(|| {
                files
                    .iter()
                    .max_by_key(|(_, _, len)| *len)
                    .map(|(index, _, _)| *index)
            })
            .ok_or_else(|| anyhow!("种子里没有可播放的文件"))?;

        let (_, selected_name, selected_len) = files
            .iter()
            .find(|(index, _, _)| *index == chosen)
            .cloned()
            .ok_or_else(|| anyhow!("选中的文件索引无效"))?;
        set_stage(
            &status,
            format!("已选择：{selected_name}，正在启用磁力下载…"),
        );

        let added = tokio::time::timeout(
            Duration::from_secs(20),
            session.add_torrent(
                AddTorrent::from_bytes(list.torrent_bytes.clone()),
                Some(AddTorrentOptions {
                    only_files: Some(vec![chosen]),
                    overwrite: true,
                    ..Default::default()
                }),
            ),
        )
        .await
        .context("启用磁力文件超时")??;
        let handle = added
            .into_handle()
            .ok_or_else(|| anyhow!("磁力会话没有返回下载句柄"))?;
        let torrent_id = handle.id();
        let url = format!("http://{address}/torrents/{torrent_id}/stream/{chosen}");

        if let Ok(mut snapshot) = status.lock() {
            snapshot.url = Some(url);
            snapshot.file_name = selected_name;
            snapshot.total_bytes = selected_len;
            snapshot.stage = "磁力数据准备中，等待 mpv 缓冲…".to_string();
        }

        while !stop.load(Ordering::Relaxed) {
            let stats = handle.stats();
            if let Ok(mut snapshot) = status.lock() {
                snapshot.progress_bytes = stats.progress_bytes;
                snapshot.total_bytes = stats.total_bytes.max(snapshot.total_bytes);
                snapshot.finished = stats.finished;
                if let Some(error) = stats.error.filter(|error| !error.is_empty()) {
                    snapshot.error = Some(error);
                } else if stats.finished {
                    snapshot.stage = "磁力文件已下载完成".to_string();
                } else {
                    snapshot.stage = format!(
                        "磁力兜底 · 后台下载 {:.1}% · 已到播放缓冲，可暂停/拖动",
                        snapshot.progress_percent()
                    );
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        server.abort();
        session.cancellation_token().cancel();
        Ok::<(), anyhow::Error>(())
    });
    drop(runtime);
    // Magnet streaming data is only a cache for the current playback. Remove
    // it once the session has stopped; startup cleanup handles crashes and
    // any file that was still briefly held open here.
    let _ = std::fs::remove_dir_all(&cleanup_root);
    if cleanup_root.exists() {
        thread::sleep(Duration::from_millis(400));
        let _ = std::fs::remove_dir_all(&cleanup_root);
    }
    result
}

fn is_video_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v", ".ts"]
        .iter()
        .any(|extension| lower.ends_with(extension))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore]
    fn live_probe_magnet_stream() {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_test_writer()
            .try_init();
        let cache = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join("torrent-probe");
        let magnet = "magnet:?xt=urn:btih:a3b4136a174e30b121a6bb6ab75b577ea7eda5f3&dn=ubuntu-24.04.5-live-server-amd64.iso&tr=https%3A%2F%2Ftorrent.ubuntu.com%2Fannounce&tr=https%3A%2F%2Fipv6.torrent.ubuntu.com%2Fannounce";
        let playback = TorrentPlayback::start(magnet.to_string(), None, cache.clone()).unwrap();
        let started = Instant::now();
        let mut url = None;
        while started.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(500));
            let status = playback.status();
            if let Some(error) = &status.error {
                panic!("magnet engine error: {error}");
            }
            eprintln!(
                "t={:.1}s stage={} progress={:.1}% {}/{}",
                started.elapsed().as_secs_f32(),
                status.stage,
                status.progress_percent(),
                status.progress_bytes,
                status.total_bytes
            );
            if let Some(found) = status.url {
                eprintln!("stream url: {found}");
                url = Some(found);
                break;
            }
        }
        let url = url.expect("magnet stream URL did not appear in 120s");
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(500));
            let status = playback.status();
            eprintln!("post-url progress {:.2}% {}/{} {}", status.progress_percent(), status.progress_bytes, status.total_bytes, status.stage);
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap();
        let mut response = client
            .get(&url)
            .header("Range", "bytes=0-65535")
            .send()
            .expect("stream request failed");
        eprintln!("stream HTTP status={} headers={:?}", response.status(), response.headers());
        assert!(response.status().is_success(), "stream HTTP error: {:?}", response.status());
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 16384];
        while bytes.len() < 65536 {
            let n = std::io::Read::read(&mut response, &mut buffer).unwrap();
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..n]);
        }
        eprintln!("stream first bytes len={} head={:02x?}", bytes.len(), &bytes[..bytes.len().min(16)]);
        assert!(bytes.len() > 1000, "stream returned too few bytes");
        drop(playback);
        let stopped = Instant::now();
        while cache.exists() && stopped.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(250));
        }
        assert!(
            !cache.exists(),
            "torrent cache should be removed after stopping playback: {}",
            cache.display()
        );
    }
}
