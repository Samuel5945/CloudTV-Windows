//! mpv process wrapper: a render-only Win32 child HWND, a JSON IPC worker,
//! and a small shared status snapshot for the GPUI player page.

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

use anyhow::{Context, Result, anyhow};
use gpui::{Bounds, Pixels, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};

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
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

static PIPE_COUNTER: AtomicU64 = AtomicU64::new(0);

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

#[derive(Clone, Default, Debug)]
pub struct PlayerStatus {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub error: Option<String>,
}

enum PlayerCommand {
    TogglePause,
    SeekRelative(f64),
    SeekAbsolute(f64),
    AddSubtitle(String),
    SetSubtitleDelay(f64),
    Stop,
}

struct PlayerInner {
    child_hwnd: *mut c_void,
    status: Arc<Mutex<PlayerStatus>>,
    sender: Option<Sender<PlayerCommand>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for PlayerInner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(PlayerCommand::Stop);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        unsafe {
            DestroyWindow(self.child_hwnd);
        }
    }
}

#[derive(Clone)]
pub struct PlayerHandle {
    inner: std::rc::Rc<PlayerInner>,
}

impl PlayerHandle {
    pub fn new(
        window: &Window,
        mpv_exe: &Path,
        media: &str,
        title: &str,
    ) -> Result<Self> {
        Self::new_with_headers(window, mpv_exe, media, title, &[])
    }

    /// Same as `new`, but adds HTTP request headers for direct cloud URLs
    /// (e.g. Quark needs its own Cookie + Referer for the temporary URL).
    pub fn new_with_headers(
        window: &Window,
        mpv_exe: &Path,
        media: &str,
        title: &str,
        headers: &[(&str, String)],
    ) -> Result<Self> {
        let parent = hwnd_from_window(window)
            .ok_or_else(|| anyhow!("GPUI window has no Win32 HWND"))?;
        let child = create_child_window(parent)?;

        let pipe_name = format!(
            r"\\.\pipe\cloudtv-gpui-{}-{}",
            std::process::id(),
            PIPE_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let mut command = Command::new(mpv_exe);
        command
            .creation_flags(CREATE_NO_WINDOW)
            .arg("--no-config")
            .arg("--idle=no")
            .arg("--force-window=yes")
            .arg("--keep-open=yes")
            .arg("--osc=no")
            .arg("--input-default-bindings=no")
            .arg("--input-vo-keyboard=no")
            .arg("--input-cursor=no")
            .arg("--hwdec=auto-safe");
        if !headers.is_empty() {
            let joined = headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}"))
                .collect::<Vec<_>>()
                .join(",");
            command.arg(format!("--http-header-fields={joined}"));
        }
        command
            .arg(format!("--input-ipc-server={pipe_name}"))
            .arg(format!("--wid={}", child as isize))
            .arg(format!("--title={title}"))
            .arg(media);

        let child_process = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                unsafe { DestroyWindow(child) };
                return Err(anyhow!("启动 mpv 失败：{error}"));
            }
        };

        // Keep mpv from outliving this process even if the worker is stuck in
        // a blocking pipe read. The handle lives for the whole app lifetime.
        attach_kill_on_close_job(&child_process);

        let status = Arc::new(Mutex::new(PlayerStatus::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let worker_status = status.clone();
        let worker_stop = stop.clone();
        let join = thread::Builder::new()
            .name("cloudtv-mpv-ipc".into())
            .spawn(move || {
                ipc_worker(child_process, pipe_name, worker_status, receiver, worker_stop)
            })
            .context("spawning mpv IPC worker")?;

        Ok(Self {
            inner: std::rc::Rc::new(PlayerInner {
                child_hwnd: child,
                status,
                sender: Some(sender),
                stop,
                join: Some(join),
            }),
        })
    }

    pub fn status(&self) -> PlayerStatus {
        self.inner
            .status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_default()
    }

    pub fn toggle_pause(&self) {
        if let Some(sender) = &self.inner.sender {
            let _ = sender.send(PlayerCommand::TogglePause);
        }
    }

    pub fn seek_relative(&self, seconds: f64) {
        if let Some(sender) = &self.inner.sender {
            let _ = sender.send(PlayerCommand::SeekRelative(seconds));
        }
    }

    pub fn seek_absolute(&self, seconds: f64) {
        if let Some(sender) = &self.inner.sender {
            let _ = sender.send(PlayerCommand::SeekAbsolute(seconds));
        }
    }

    pub fn add_subtitle(&self, path: &Path) {
        if let Some(sender) = &self.inner.sender {
            let _ = sender.send(PlayerCommand::AddSubtitle(path.to_string_lossy().to_string()));
        }
    }

    pub fn set_subtitle_delay(&self, seconds: f64) {
        if let Some(sender) = &self.inner.sender {
            let _ = sender.send(PlayerCommand::SetSubtitleDelay(seconds));
        }
    }

    /// Called from the GPUI canvas prepaint hook so the native video surface
    /// follows the element's laid-out bounds on resize/fullscreen.
    pub fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        let device = bounds.to_device_pixels(window.scale_factor());
        let x = i32::from(device.origin.x);
        let y = i32::from(device.origin.y);
        let width = i32::from(device.size.width).max(1);
        let height = i32::from(device.size.height).max(1);
        unsafe {
            SetWindowPos(
                self.inner.child_hwnd,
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

fn create_child_window(parent: *mut c_void) -> Result<*mut c_void> {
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
        return Err(anyhow!(
            "CreateWindowExW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    unsafe {
        // Input belongs to GPUI; the video surface is render-only.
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
    Ok(child)
}

fn attach_kill_on_close_job(child: &Child) {
    // One process-wide job object. Every mpv is assigned to it immediately;
    // when the app dies (even during a crash), the OS closes the job handle
    // and terminates any surviving mpv. Explicit Drop still handles the
    // normal path.
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::io::AsRawHandle;
        use std::sync::OnceLock;

        #[repr(C)]
        struct BasicLimitInformation {
            per_process_user_time_limit: i64,
            per_job_user_time_limit: i64,
            limit_flags: u32,
            minimum_working_set_size: usize,
            maximum_working_set_size: usize,
            active_process_limit: u32,
            affinity: usize,
            priority_class: u32,
            scheduling_class: u32,
        }

        #[repr(C)]
        struct IoCounters {
            read_operation_count: u64,
            write_operation_count: u64,
            other_operation_count: u64,
            read_transfer_count: u64,
            write_transfer_count: u64,
            other_transfer_count: u64,
        }

        #[repr(C)]
        struct ExtendedLimitInformation {
            basic: BasicLimitInformation,
            io: IoCounters,
            process_memory_limit: usize,
            job_memory_limit: usize,
            peak_process_memory_used: usize,
            peak_job_memory_used: usize,
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> *mut c_void;
            fn SetInformationJobObject(
                job: *mut c_void,
                class: u32,
                info: *mut c_void,
                length: u32,
            ) -> i32;
            fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        }

        static JOB: OnceLock<usize> = OnceLock::new();
        let job = *JOB.get_or_init(|| unsafe {
            let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut info: ExtendedLimitInformation = std::mem::zeroed();
            info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(
                job,
                9, // JobObjectExtendedLimitInformation
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<ExtendedLimitInformation>() as u32,
            );
            job as usize
        });
        if job != 0 {
            unsafe {
                let _ = AssignProcessToJobObject(
                    job as *mut c_void,
                    child.as_raw_handle() as *mut c_void,
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    let _ = child;
}

fn ipc_worker(
    mut child: Child,
    pipe_name: String,
    status: Arc<Mutex<PlayerStatus>>,
    receiver: Receiver<PlayerCommand>,
    stop: Arc<AtomicBool>,
) {
    let mut file = None;
    let mut last_error = String::new();
    for _ in 0..200 {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match OpenOptions::new().read(true).write(true).open(&pipe_name) {
            Ok(handle) => {
                file = Some(handle);
                break;
            }
            Err(error) => {
                last_error = error.to_string();
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    let Some(file) = file else {
        if let Ok(mut snapshot) = status.lock() {
            snapshot.error = Some(format!("连接 mpv IPC 超时：{last_error}"));
        }
        terminate(&mut child);
        return;
    };

    let Ok(mut reader) = file.try_clone().map(BufReader::new) else {
        if let Ok(mut snapshot) = status.lock() {
            snapshot.error = Some("无法复制 mpv IPC 句柄".into());
        }
        terminate(&mut child);
        return;
    };
    let mut writer = file;
    let mut next_request_id = 1i64;
    let mut next_poll = Instant::now();
    let mut failed = false;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        while let Ok(command) = receiver.try_recv() {
            match handle_command(command, &mut writer, &mut reader, &mut next_request_id, &status) {
                Ok(true) => {}
                Ok(false) => {
                    failed = false;
                    break;
                }
                Err(error) => {
                    set_error(&status, format!("mpv 控制失败：{error}"));
                    failed = true;
                    break;
                }
            }
        }
        if failed {
            break;
        }

        if Instant::now() >= next_poll {
            if let Err(error) = poll_status(&mut writer, &mut reader, &mut next_request_id, &status) {
                set_error(&status, format!("mpv IPC 断开：{error}"));
                break;
            }
            next_poll = Instant::now() + Duration::from_millis(250);
        }

        match receiver.recv_timeout(Duration::from_millis(25)) {
            Ok(command) => match handle_command(
                command,
                &mut writer,
                &mut reader,
                &mut next_request_id,
                &status,
            ) {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    set_error(&status, format!("mpv 控制失败：{error}"));
                    break;
                }
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if let Ok(Some(exit)) = child.try_wait() {
            if let Ok(mut snapshot) = status.lock() {
                if !snapshot.ended && snapshot.error.is_none() {
                    snapshot.error = Some(format!("mpv 已退出（{exit}）"));
                }
            }
            break;
        }
    }

    terminate(&mut child);
}

fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn set_error(status: &Arc<Mutex<PlayerStatus>>, error: String) {
    if let Ok(mut snapshot) = status.lock() {
        if !snapshot.error.as_deref().unwrap_or("").contains("mpv IPC 断开") {
            snapshot.error = Some(error);
        }
    }
}

fn handle_command(
    command: PlayerCommand,
    writer: &mut File,
    reader: &mut BufReader<File>,
    next_id: &mut i64,
    status: &Arc<Mutex<PlayerStatus>>,
) -> Result<bool> {
    match command {
        PlayerCommand::Stop => Ok(false),
        PlayerCommand::TogglePause => {
            let paused = status.lock().map(|s| s.paused).unwrap_or(false);
            request(
                writer,
                reader,
                next_id,
                json!(["set_property", "pause", !paused]),
            )?;
            Ok(true)
        }
        PlayerCommand::SeekRelative(delta) => {
            // Seeking while mpv is still opening the stream may fail; the
            // status poll will surface a dead IPC pipe if it is real.
            let _ = request(
                writer,
                reader,
                next_id,
                json!(["seek", delta, "relative"]),
            );
            Ok(true)
        }
        PlayerCommand::SeekAbsolute(seconds) => {
            let _ = request(
                writer,
                reader,
                next_id,
                json!(["seek", seconds, "absolute"]),
            );
            Ok(true)
        }
        PlayerCommand::AddSubtitle(path) => {
            let _ = request(
                writer,
                reader,
                next_id,
                json!(["sub-add", path, "select"]),
            );
            Ok(true)
        }
        PlayerCommand::SetSubtitleDelay(seconds) => {
            let _ = request(
                writer,
                reader,
                next_id,
                json!(["set_property", "sub-delay", seconds]),
            );
            Ok(true)
        }
    }
}

fn poll_status(
    writer: &mut File,
    reader: &mut BufReader<File>,
    next_id: &mut i64,
    status: &Arc<Mutex<PlayerStatus>>,
) -> Result<()> {
    // While mpv is still opening the HTTP stream these properties are
    // legitimately absent. Treat "property unavailable" as "no new value"
    // instead of tearing down the IPC worker before the first frame.
    let position = optional_property(writer, reader, next_id, "time-pos")?;
    let duration = optional_property(writer, reader, next_id, "duration")?;
    let paused = optional_property(writer, reader, next_id, "pause")?;
    let ended = optional_property(writer, reader, next_id, "eof-reached")?;
    if let Ok(mut snapshot) = status.lock() {
        if let Some(value) = position.as_ref().and_then(Value::as_f64) {
            snapshot.position = value;
        }
        if let Some(value) = duration.as_ref().and_then(Value::as_f64) {
            snapshot.duration = value;
        }
        if let Some(value) = paused.as_ref().and_then(Value::as_bool) {
            snapshot.paused = value;
        }
        if let Some(value) = ended.as_ref().and_then(Value::as_bool) {
            snapshot.ended = value;
        }
    }
    Ok(())
}

fn optional_property(
    writer: &mut File,
    reader: &mut BufReader<File>,
    next_id: &mut i64,
    property: &str,
) -> Result<Option<Value>> {
    match get_property(writer, reader, next_id, property) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.to_string().contains("property unavailable") => Ok(None),
        Err(error) => Err(error),
    }
}

fn get_property(
    writer: &mut File,
    reader: &mut BufReader<File>,
    next_id: &mut i64,
    property: &str,
) -> Result<Value> {
    let data = request(writer, reader, next_id, json!(["get_property", property]))?;
    Ok(data)
}

fn request(
    writer: &mut File,
    reader: &mut BufReader<File>,
    next_id: &mut i64,
    command: Value,
) -> Result<Value> {
    let id = *next_id;
    *next_id += 1;
    let line = serde_json::to_string(&json!({"command": command, "request_id": id}))?;
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()?;

    loop {
        let mut response = String::new();
        let read = reader.read_line(&mut response)?;
        if read == 0 {
            return Err(anyhow!("mpv IPC 管道已关闭"));
        }
        let value: Value = match serde_json::from_str(response.trim()) {
            Ok(value) => value,
            Err(_) => continue,
        };
        if value.get("request_id").and_then(Value::as_i64) != Some(id) {
            continue;
        }
        match value.get("error").and_then(Value::as_str) {
            Some("success") => return Ok(value.get("data").cloned().unwrap_or(Value::Null)),
            Some(error) => return Err(anyhow!("{error}")),
            None => return Ok(Value::Null),
        }
    }
}

/// Find mpv.exe: explicit env override, beside the app, bundled subdir, or
/// the runtime extracted by the C# client.
pub fn find_mpv() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(path) = std::env::var("CLOUDTV_MPV") {
        candidates.push(PathBuf::from(path));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("mpv.exe"));
            candidates.push(dir.join("mpv").join("mpv.exe"));
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(&local).join("CloudTV").join("mpv").join("mpv.exe"));
    }
    candidates.push(PathBuf::from(
        r"windows\CloudTv.Desktop\Assets\mpv\mpv.exe",
    ));
    candidates.into_iter().find(|path| path.is_file())
}

/// Also useful for the spike binary's direct path argument.
#[allow(dead_code)]
pub fn default_mpv_path() -> Option<PathBuf> {
    find_mpv()
}
