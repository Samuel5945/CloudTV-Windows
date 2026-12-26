//! Rust-owned cloud-drive login window.
//!
//! A separate tao window hosts a WebView2 (wry) inside its own thread. After
//! the user logs in, the login cookie is saved with the existing DPAPI format
//! (cloud::save_session) so the rest of the app can use it immediately.

use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use tao::dpi::LogicalSize as TaoLogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::EventLoopBuilderExtWindows;
use tao::window::WindowBuilder;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebContext, WebViewBuilder};

use crate::cloud;

/// Open the login window for `"quark"` or `"baidu"` in a background thread.
/// The caller stays free to keep running the GPUI event loop.
pub fn spawn_provider_login(provider: &str, data_root: PathBuf) -> Result<()> {
    if provider != "quark" && provider != "baidu" {
        return Err(anyhow!("不支持的网盘登录类型：{provider}"));
    }
    let provider = provider.to_string();
    let error_log = data_root.join("login-error.log");
    let error_log_for_thread = error_log.clone();
    thread::Builder::new()
        .name(format!("cloudtv-login-{provider}"))
        .spawn(move || {
            if let Err(error) = run_login_window(&provider, data_root) {
                let _ = std::fs::write(
                    &error_log_for_thread,
                    format!("CloudTV Next login window failed:\n{error:#}\n"),
                );
                eprintln!("CloudTV Next login window failed: {error:#}");
            } else {
                let _ = std::fs::remove_file(&error_log_for_thread);
            }
        })
        .context("启动网盘登录窗口线程")?;
    Ok(())
}

fn run_login_window(provider: &str, data_root: PathBuf) -> Result<()> {
    let is_quark = provider == "quark";
    let (url, title) = if is_quark {
        ("https://pan.quark.cn/", "CloudTV Next · 连接夸克网盘")
    } else {
        ("https://pan.baidu.com/disk/main", "CloudTV Next · 连接百度网盘")
    };

    // This window runs in its own thread so it does not block GPUI.
    let mut event_loop_builder = EventLoopBuilder::new();
    event_loop_builder.with_any_thread(true);
    let event_loop = event_loop_builder.build();
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(TaoLogicalSize::new(1260.0, 840.0))
        .build(&event_loop)
        .context("创建网盘登录窗口")?;

    let webview_data = data_root.join("webview2-next");
    std::fs::create_dir_all(&webview_data).ok();
    let mut context = WebContext::new(Some(webview_data));
    let bounds = Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(1260.0, 840.0).into(),
    };
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
        .with_bounds(bounds)
        .with_initialization_script("document.documentElement.style.zoom='0.8';")
        .build_as_child(&window)
        .map_err(|error| {
            anyhow!(
                "无法启动 WebView2 登录页（需要 Microsoft Edge WebView2 Runtime）：{error}"
            )
        })?;

    let provider_owned = provider.to_string();
    let mut next_check = Instant::now() + Duration::from_millis(1200);
    let mut saved = false;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(700));
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if !saved {
                    if let Some(cookie) = collect_cookie(&webview, is_quark) {
                        if has_login_cookie(&cookie, is_quark) {
                            let _ = cloud::save_session(&data_root, &provider_owned, &cookie);
                        }
                    }
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::MainEventsCleared if !saved => {
                if Instant::now() < next_check {
                    return;
                }
                next_check = Instant::now() + Duration::from_millis(1100);
                let current_url = webview.url().unwrap_or_default();
                let Some(cookie) = collect_cookie(&webview, is_quark) else {
                    return;
                };
                if !has_login_cookie(&cookie, is_quark) || !login_page_ready(is_quark, &current_url) {
                    return;
                }
                match cloud::save_session(&data_root, &provider_owned, &cookie) {
                    Ok(()) => {
                        saved = true;
                        *control_flow = ControlFlow::Exit;
                    }
                    Err(error) => eprintln!("CloudTV Next login save failed: {error:#}"),
                }
            }
            _ => {}
        }
    });
}

fn collect_cookie(webview: &wry::WebView, is_quark: bool) -> Option<String> {
    let urls: &[&str] = if is_quark {
        &[
            "https://pan.quark.cn/",
            "https://drive.quark.cn/",
            "https://drive-pc.quark.cn/",
        ]
    } else {
        &["https://pan.baidu.com/"]
    };
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    for url in urls {
        let Ok(cookies) = webview.cookies_for_url(url) else {
            continue;
        };
        for cookie in cookies {
            let pair = format!("{}={}", cookie.name(), cookie.value());
            if seen.insert(pair.clone()) {
                parts.push(pair);
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

fn has_login_cookie(cookie: &str, is_quark: bool) -> bool {
    cookie.split("; ").any(|pair| {
        let name = pair.split('=').next().unwrap_or("");
        if is_quark {
            name == "__puus" || name == "__pus"
        } else {
            name.to_ascii_uppercase().starts_with("BDUSS")
        }
    })
}

fn login_page_ready(is_quark: bool, url: &str) -> bool {
    if is_quark {
        url.contains("pan.quark.cn")
    } else {
        let lower = url.to_ascii_lowercase();
        lower.contains("pan.baidu.com") && (lower.contains("/disk") || lower.contains("/main"))
    }
}
