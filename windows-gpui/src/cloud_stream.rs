//! Tiny localhost HTTP Range proxy for cloud-drive download URLs.
//!
//! mpv receives only `http://127.0.0.1:<port>/stream`; the real URL and the
//! Cookie/Referer headers stay inside this process and are attached to the
//! upstream request by reqwest (system TLS). This mirrors the C# client's
//! RangeHttpServer/HttpRangeStream approach and fixes mpv/curl's CA failure
//! on Quark's download CDN without disabling TLS verification.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};

pub struct LocalCloudStream {
    url: String,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl LocalCloudStream {
    pub fn start(target: String, headers: Vec<(String, String)>) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).context("绑定本地视频代理端口")?;
        let address = listener.local_addr().context("读取本地代理地址")?;
        listener.set_nonblocking(true).context("设置代理监听模式")?;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .context("创建云盘代理 HTTP 客户端")?;
        let shared = Arc::new(ProxyContext {
            target,
            headers,
            client,
        });
        let join = thread::Builder::new()
            .name("novaplay-cloud-range".to_string())
            .spawn(move || {
                while !worker_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let context = shared.clone();
                            let _ = thread::Builder::new()
                                .name("novaplay-cloud-range-conn".to_string())
                                .spawn(move || {
                                    if let Err(error) = handle_connection(stream, &context) {
                                        eprintln!("novaplay cloud proxy connection ended: {error:#}");
                                    }
                                });
                        }
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(15));
                        }
                        Err(error) => {
                            eprintln!("novaplay cloud proxy accept failed: {error}");
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })
            .context("启动本地云盘代理线程")?;
        Ok(Self {
            url: format!("http://{address}/stream"),
            stop,
            join: Some(join),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for LocalCloudStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct ProxyContext {
    target: String,
    headers: Vec<(String, String)>,
    client: reqwest::blocking::Client,
}

fn handle_connection(mut stream: TcpStream, context: &ProxyContext) -> Result<()> {
    stream.set_nonblocking(false).ok();
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let request = read_request_headers(&mut stream)?;
    let Some(request) = request else {
        return Ok(());
    };
    let mut lines = request.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_ascii_uppercase();
    let range = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("range") {
            Some(value.trim().to_string())
        } else {
            None
        }
    });
    if method != "GET" && method != "HEAD" {
        write_http_error(&mut stream, 405, "Method Not Allowed")?;
        return Ok(());
    }

    let mut request_builder = if method == "HEAD" {
        context.client.head(&context.target)
    } else {
        context.client.get(&context.target)
    };
    for (name, value) in &context.headers {
        request_builder = request_builder.header(name.as_str(), value.as_str());
    }
    request_builder = request_builder.header("Accept-Encoding", "identity");
    if let Some(range) = &range {
        request_builder = request_builder.header("Range", range);
    }
    let mut response = request_builder.send().context("向云盘上游请求视频")?;
    let status = response.status();
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("")
    );
    let copy_headers = ["content-type", "content-length", "content-range", "accept-ranges"];
    for name in copy_headers {
        if let Some(value) = response.headers().get(name) {
            if let Ok(value) = value.to_str() {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
        }
    }
    head.push_str("connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()?;

    if method == "HEAD" {
        return Ok(());
    }
    let mut buffer = [0u8; 65536];
    loop {
        match response.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if let Err(error) = stream.write_all(&buffer[..count]) {
                    // mpv closes the request after closing/seeking; stop
                    // reading from upstream without logging a failure.
                    let _ = error;
                    break;
                }
            }
            Err(error) => {
                return Err(anyhow!("读取云盘上游流失败：{error}"));
            }
        }
    }
    let _ = stream.flush();
    Ok(())
}

fn read_request_headers(stream: &mut TcpStream) -> Result<Option<String>> {
    let mut buffer = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(count) => {
                buffer.extend_from_slice(&chunk[..count]);
                if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                    return Ok(Some(String::from_utf8_lossy(&buffer).to_string()));
                }
                if buffer.len() > 64 * 1024 {
                    return Err(anyhow!("HTTP 请求头过大"));
                }
            }
            Err(error) if error.kind() == ErrorKind::TimedOut => {
                return Err(anyhow!("等待 mpv 请求超时"));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn write_http_error(stream: &mut TcpStream, code: u16, reason: &str) -> Result<()> {
    let response = format!(
        "HTTP/1.1 {code} {reason}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()?;
    Ok(())
}
