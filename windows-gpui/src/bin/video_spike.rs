#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    ffi::c_void,
    os::windows::process::CommandExt,
    process::{Child, Command},
};

use gpui::{
    App, Bounds, Context, FocusHandle, Focusable, IntoElement, KeyBinding, Pixels, Render, Window,
    WindowBounds, WindowOptions, actions, canvas, div, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

actions!(video_spike, [ToggleFullscreen, Quit]);

const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const SS_BLACKRECT: u32 = 0x0000_0004;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;
const SWP_NOZORDER: u32 = 0x0004;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: *mut c_void,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *mut c_void,
    ) -> *mut c_void;
    fn SetWindowPos(
        hwnd: *mut c_void,
        insert_after: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn EnableWindow(hwnd: *mut c_void, enable: i32) -> i32;
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hwnd_from_window(window: &Window) -> Option<*mut c_void> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as *mut c_void),
        _ => None,
    }
}

struct VideoHost {
    child_hwnd: *mut c_void,
    mpv: Child,
    video_path: String,
}

impl VideoHost {
    fn new(parent: *mut c_void, mpv_exe: &str, video_path: &str) -> anyhow::Result<Self> {
        let class = wide("STATIC");
        let title = wide("");
        let style = WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | SS_BLACKRECT;
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let child = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                class.as_ptr(),
                title.as_ptr(),
                style,
                0,
                0,
                64,
                64,
                parent,
                std::ptr::null_mut(),
                instance,
                std::ptr::null_mut(),
            )
        };
        if child.is_null() {
            anyhow::bail!("CreateWindowExW failed: {}", std::io::Error::last_os_error());
        }
        // Input belongs to GPUI, not to the mpv surface.
        unsafe {
            EnableWindow(child, 0);
            SetWindowPos(
                child,
                std::ptr::null_mut(),
                0,
                0,
                64,
                64,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            );
        }

        let mut command = Command::new(mpv_exe);
        command
            .creation_flags(CREATE_NO_WINDOW)
            .arg("--no-config")
            .arg("--idle=no")
            .arg("--force-window=yes")
            .arg("--keep-open=yes")
            .arg("--loop-file=inf")
            .arg("--osc=no")
            .arg("--input-default-bindings=no")
            .arg("--input-vo-keyboard=no")
            .arg("--input-cursor=no")
            .arg("--hwdec=auto-safe")
            .arg("--volume=0")
            .arg(format!("--wid={}", child as isize))
            .arg(video_path);

        match command.spawn() {
            Ok(mpv) => Ok(Self {
                child_hwnd: child,
                mpv,
                video_path: video_path.to_string(),
            }),
            Err(error) => {
                unsafe { DestroyWindow(child) };
                Err(error.into())
            }
        }
    }

    fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        let device = bounds.to_device_pixels(window.scale_factor());
        let x = i32::from(device.origin.x);
        let y = i32::from(device.origin.y);
        let width = i32::from(device.size.width).max(1);
        let height = i32::from(device.size.height).max(1);
        unsafe {
            SetWindowPos(
                self.child_hwnd,
                std::ptr::null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            );
        }
    }
}

impl Drop for VideoHost {
    fn drop(&mut self) {
        let _ = self.mpv.kill();
        let _ = self.mpv.wait();
        unsafe {
            DestroyWindow(self.child_hwnd);
        }
    }
}

struct VideoSpike {
    video: std::rc::Rc<VideoHost>,
    focus_handle: FocusHandle,
}

impl Focusable for VideoSpike {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl VideoSpike {
    fn toggle_fullscreen(
        &mut self,
        _: &ToggleFullscreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.toggle_fullscreen();
        cx.notify();
    }
}

impl Render for VideoSpike {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let video = self.video.clone();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .size_full()
            .p_6()
            .bg(rgb(0x0d1524))
            .text_color(rgb(0xe6edf7))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_fullscreen))
            .child(div().text_2xl().child("NovaPlay · GPUI × mpv spike"))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0x8ea3bf))
                    .child("mpv.exe child HWND inside a GPUI window · F11 fullscreen · Ctrl+Q quit"),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .bg(rgb(0x020617))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                video.place(bounds, window);
                            },
                            |_, _, _, _| {},
                        )
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(0x8ea3bf))
                    .child(format!("source: {}", self.video.video_path)),
            )
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mpv = args.get(1).cloned().unwrap_or_else(|| {
        r"C:\Users\PC\AppData\Local\NovaPlay\mpv\mpv.exe".to_string()
    });
    let video = args.get(2).cloned().unwrap_or_else(|| {
        r"D:\githubrepos\novaplay\windows\NovaPlay.Desktop\Assets\Media\sintel_trailer.mp4".to_string()
    });

    application().run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("f11", ToggleFullscreen, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());

        let bounds = Bounds::centered(None, size(px(960.0), px(640.0)), cx);
        let video_for_window = video.clone();
        let mpv_for_window = mpv.clone();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                let parent = hwnd_from_window(window).expect("GPUI window has no Win32 HWND");
                let host = VideoHost::new(parent, &mpv_for_window, &video_for_window)
                    .expect("failed to create the mpv child window");
                let host = std::rc::Rc::new(host);
                let host_for_view = host.clone();
                cx.new(move |cx| VideoSpike {
                    video: host_for_view,
                    focus_handle: cx.focus_handle(),
                })
            },
        );

        cx.spawn(async move |cx| {
            let window = opened.await?;
            window.update(cx, |view, window, cx| {
                window.focus(&view.focus_handle, cx);
                cx.activate(true);
            })?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    });
}
