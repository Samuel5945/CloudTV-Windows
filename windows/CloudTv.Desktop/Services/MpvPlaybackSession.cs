using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Text.Json;

namespace CloudTv.Desktop.Services;

/// <summary>
/// One embedded mpv process. A Win32 child window is positioned over the XAML
/// video surface and passed to mpv via --wid. The mpv IPC pipe powers the
/// play/pause, seek and time display controls in PlayerPage.
/// </summary>
public sealed class MpvPlaybackSession : IAsyncDisposable
{
    private const uint WsChild = 0x40000000;
    private const uint WsVisible = 0x10000000;
    private const uint WsClipChildren = 0x02000000;
    private const uint WsClipSiblings = 0x04000000;
    private const uint SsBlackRect = 0x00000004;
    private const uint SwpNoActivate = 0x0010;
    private const uint SwpFrameChanged = 0x0020;
    private const uint SwpShowWindow = 0x0040;

    private Process? _process;
    private MpvIpcClient? _ipc;
    private IntPtr _hwnd;
    private int _disposed;

    public string LogFile { get; }
    public string Url { get; }
    public double Position { get; private set; }
    public double Duration { get; private set; }
    public bool IsPaused { get; private set; }
    public bool Ended { get; private set; }
    public bool HasExited => _process is null || _process.HasExited;

    private MpvPlaybackSession(Process process, MpvIpcClient ipc, IntPtr hwnd, string logFile, string url)
    {
        _process = process;
        _ipc = ipc;
        _hwnd = hwnd;
        LogFile = logFile;
        Url = url;
    }

    public static async Task<MpvPlaybackSession> StartAsync(
        IntPtr parentHwnd,
        int x,
        int y,
        int width,
        int height,
        string url,
        string storageRoot,
        bool hardwareDecoding,
        CancellationToken token)
    {
        var mpvExe = await MpvRuntime.EnsureAsync(storageRoot, token);
        var logs = Path.Combine(storageRoot, "logs");
        Directory.CreateDirectory(logs);
        var logFile = Path.Combine(logs, $"mpv-{DateTime.Now:yyyyMMdd-HHmmss}-{Environment.ProcessId}.log");
        var pipeName = "cloudtv-mpv-" + Guid.NewGuid().ToString("N");
        var hwnd = CreateChildWindow(parentHwnd, x, y, width, height);
        Process? process = null;
        MpvIpcClient? ipc = null;
        try
        {
            var startInfo = new ProcessStartInfo
            {
                FileName = mpvExe,
                UseShellExecute = false,
                CreateNoWindow = true,
                WorkingDirectory = Path.GetDirectoryName(mpvExe)!,
            };
            foreach (var argument in new[]
                     {
                         "--no-config",
                         "--idle=no",
                         "--force-window=yes",
                         "--keep-open=yes",
                         "--osc=no",
                         "--osd-level=0",
                         "--input-default-bindings=no",
                         hardwareDecoding ? "--hwdec=auto-safe" : "--hwdec=no",
                         "--demuxer-max-bytes=64MiB",
                         "--demuxer-readahead-secs=30",
                         "--volume=80",
                         "--wid=" + hwnd.ToInt64().ToString(CultureInfo.InvariantCulture),
                         @"--input-ipc-server=\\.\pipe\" + pipeName,
                         "--log-file=" + logFile,
                         "--msg-level=all=info",
                         url,
                     })
            {
                startInfo.ArgumentList.Add(argument);
            }

            process = new Process { StartInfo = startInfo };
            if (!process.Start())
            {
                throw new InvalidOperationException("mpv 进程没有启动。");
            }

            ipc = await MpvIpcClient.ConnectAsync(pipeName, TimeSpan.FromSeconds(12), token);
            var session = new MpvPlaybackSession(process, ipc, hwnd, logFile, url);
            return session;
        }
        catch (Exception ex)
        {
            try { process?.Kill(entireProcessTree: true); } catch { }
            try { if (ipc is not null) await ipc.DisposeAsync(); } catch { }
            try { if (hwnd != IntPtr.Zero) DestroyWindow(hwnd); } catch { }
            var tail = ReadLogTail(logFile);
            throw new InvalidOperationException("无法启动 mpv 播放器。" + (tail.Length > 0 ? " mpv 日志：" + tail : string.Empty), ex);
        }
    }

    public async Task RefreshAsync(CancellationToken token = default)
    {
        if (_ipc is null)
        {
            return;
        }

        try
        {
            var position = await GetNumberAsync("time-pos", token);
            if (position is not null) Position = position.Value;
            var duration = await GetNumberAsync("duration", token);
            if (duration is not null) Duration = duration.Value;
            var pause = await GetBoolAsync("pause", token);
            if (pause is not null) IsPaused = pause.Value;
            var ended = await GetBoolAsync("eof-reached", token);
            if (ended is not null) Ended = ended.Value;
        }
        catch (Exception ex) when (ex is IOException or TimeoutException or OperationCanceledException or ObjectDisposedException)
        {
            // mpv may have exited (end of file or user quit). The UI checks HasExited.
        }
    }

    private async Task<double?> GetNumberAsync(string name, CancellationToken token)
    {
        var data = await _ipc!.GetPropertyAsync(name, token);
        if (data is { ValueKind: JsonValueKind.Number } value)
        {
            return value.GetDouble();
        }

        return null;
    }

    private async Task<bool?> GetBoolAsync(string name, CancellationToken token)
    {
        var data = await _ipc!.GetPropertyAsync(name, token);
        return data?.ValueKind switch
        {
            JsonValueKind.True => true,
            JsonValueKind.False => false,
            _ => null,
        };
    }

    public async Task TogglePauseAsync()
    {
        if (_ipc is null)
        {
            return;
        }

        if (Ended)
        {
            await SeekAsync(0);
            IsPaused = false;
            await _ipc.CommandAsync("set_property", "pause", false);
            Ended = false;
            return;
        }

        IsPaused = !IsPaused;
        await _ipc.CommandAsync("set_property", "pause", IsPaused);
    }

    public async Task SetPausedAsync(bool paused)
    {
        if (_ipc is null)
        {
            return;
        }

        IsPaused = paused;
        await _ipc.CommandAsync("set_property", "pause", paused);
    }

    public async Task SeekAsync(double seconds)
    {
        if (_ipc is null)
        {
            return;
        }

        var maximum = Duration > 0 ? Duration : double.MaxValue;
        var clamped = Math.Clamp(seconds, 0, maximum);
        await _ipc.CommandAsync("seek", clamped, "absolute+exact");
        Position = clamped;
        Ended = false;
    }

    public void UpdateBounds(int x, int y, int width, int height)
    {
        if (_hwnd == IntPtr.Zero)
        {
            return;
        }

        SetWindowPos(
            _hwnd,
            IntPtr.Zero,
            x,
            y,
            Math.Max(1, width),
            Math.Max(1, height),
            SwpNoActivate | SwpShowWindow | SwpFrameChanged);
    }

    private static IntPtr CreateChildWindow(IntPtr parent, int x, int y, int width, int height)
    {
        var style = WsChild | WsVisible | WsClipChildren | WsClipSiblings | SsBlackRect;
        var hwnd = CreateWindowExW(
            0,
            "STATIC",
            string.Empty,
            style,
            x,
            y,
            Math.Max(1, width),
            Math.Max(1, height),
            parent,
            IntPtr.Zero,
            GetModuleHandleW(null),
            IntPtr.Zero);
        if (hwnd == IntPtr.Zero)
        {
            throw new Win32Exception(Marshal.GetLastWin32Error(), "创建视频宿主窗口失败。");
        }

        SetWindowPos(hwnd, IntPtr.Zero, x, y, Math.Max(1, width), Math.Max(1, height),
            SwpNoActivate | SwpShowWindow | SwpFrameChanged);
        return hwnd;
    }

    private static string ReadLogTail(string path)
    {
        try
        {
            if (!File.Exists(path))
            {
                return string.Empty;
            }

            var lines = File.ReadAllLines(path);
            return string.Join(" | ", lines.TakeLast(6).Select(line => line.Trim()));
        }
        catch
        {
            return string.Empty;
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0)
        {
            return;
        }

        if (_ipc is not null)
        {
            try
            {
                await _ipc.RequestAsync(["quit"]).WaitAsync(TimeSpan.FromMilliseconds(500));
            }
            catch
            {
                // mpv closes the pipe while answering quit.
            }
        }

        try
        {
            if (_process is not null && !_process.HasExited)
            {
                await Task.Delay(250);
                if (!_process.HasExited)
                {
                    _process.Kill(entireProcessTree: true);
                }
            }
        }
        catch
        {
            // best-effort process cleanup
        }

        try { if (_ipc is not null) await _ipc.DisposeAsync(); } catch { }
        try { if (_hwnd != IntPtr.Zero) DestroyWindow(_hwnd); } catch { }
        _hwnd = IntPtr.Zero;
        _process?.Dispose();
        _process = null;
        _ipc = null;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr CreateWindowExW(
        uint exStyle,
        string className,
        string windowName,
        uint style,
        int x,
        int y,
        int width,
        int height,
        IntPtr parent,
        IntPtr menu,
        IntPtr instance,
        IntPtr param);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool DestroyWindow(IntPtr hwnd);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool SetWindowPos(
        IntPtr hwnd,
        IntPtr insertAfter,
        int x,
        int y,
        int width,
        int height,
        uint flags);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr GetModuleHandleW(string? moduleName);
}
