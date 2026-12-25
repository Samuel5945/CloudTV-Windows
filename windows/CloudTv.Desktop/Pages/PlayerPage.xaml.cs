using CloudTv.Desktop.Models;
using CloudTv.Desktop.Services;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Navigation;
using Windows.Foundation;

namespace CloudTv.Desktop.Pages;

public sealed partial class PlayerPage : Page
{
    private const string PlayGlyph = "\uE768";
    private const string PauseGlyph = "\uE769";

    private PlaybackStartRequest? _request;
    private TorrentSession? _torrentSession;
    private MpvPlaybackSession? _mpv;
    private CancellationTokenSource? _playCts;
    private DispatcherQueueTimer? _timer;
    private DispatcherQueueTimer? _seekTimer;
    private int _generation;
    private bool _updatingSlider;
    private bool _draggingSlider;
    private bool _hasFirstFrame;
    private double _pendingSeek;
    private string? _lastError;

    public PlayerPage()
    {
        InitializeComponent();
    }

    protected override async void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        if (e.Parameter is not PlaybackStartRequest request)
        {
            App.Shell.GoBack("home");
            return;
        }

        _request = request;
        BindRequest(request);
        await StartPlaybackAsync(request);
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        base.OnNavigatedFrom(e);
        _generation++;
        try { _playCts?.Cancel(); } catch { }
        _playCts = null;
        _ = StopCurrentAsync();
    }

    private void BindRequest(PlaybackStartRequest request)
    {
        var source = request.Source;
        var media = request.Media;
        TitleText.Text = media.Title;
        SubtitleText.Text = media.IsSeries
            ? $"{media.OriginalTitle}  ·  {media.MetaLine}  ·  S{request.Season:00}E{request.Episode:00}"
            : $"{media.OriginalTitle}  ·  {media.MetaLine}";
        ProviderBadge.Background = source.ProviderBrush;
        ProviderGlyphText.Text = source.ProviderGlyph;
        SourceNameText.Text = $"{source.ProviderName} · {source.Origin}";
        SourceMetricText.Text = source.MetricText;
        SourceSizeText.Text = source.SizeText;
        FileNameText.Text = source.FileName;
    }

    private async Task StartPlaybackAsync(PlaybackStartRequest request)
    {
        _playCts?.Cancel();
        _playCts?.Dispose();
        _playCts = new CancellationTokenSource();
        var cts = _playCts;
        var generation = ++_generation;

        await StopCurrentAsync();
        _hasFirstFrame = false;

        _updatingSlider = true;
        try
        {
            SeekSlider.Maximum = 1;
            SeekSlider.Value = 0;
        }
        finally
        {
            _updatingSlider = false;
        }

        TimeText.Text = "0:00 / 0:00";
        PlayPauseIcon.Glyph = PlayGlyph;
        PlayPauseButton.IsEnabled = false;
        SeekSlider.IsEnabled = false;
        RetryButton.Visibility = Visibility.Collapsed;
        _lastError = null;
        LoadingRing.IsActive = true;
        LoadingTitle.Text = "正在准备片源…";
        LoadingDetail.Text = "正在向节点获取种子元数据，请稍候。";
        LoadingLayer.Visibility = Visibility.Visible;
        StatusText.Text = "正在搜索并连接 P2P 节点…";

        var progress = new Progress<TorrentStatus>(status =>
        {
            if (generation == _generation)
            {
                ApplyTorrentStatus(status);
            }
        });

        try
        {
            var session = await TorrentStreamService.Shared.StartAsync(
                request.Media,
                request.Source,
                request.Season,
                request.Episode,
                App.StorageRoot,
                progress,
                cts.Token);

            if (generation != _generation || cts.IsCancellationRequested)
            {
                await session.DisposeAsync();
                return;
            }

            _torrentSession = session;
            FileNameText.Text = Path.GetFileName(session.FileName);
            LoadingTitle.Text = "正在启动播放器…";
            LoadingDetail.Text = $"文件：{Path.GetFileName(session.FileName)}\n正在启动 mpv 并读取片源…";

            if (!await WaitForVideoBoundsAsync(cts.Token))
            {
                throw new InvalidOperationException("播放器区域还没有准备好。");
            }

            TryGetVideoBounds(out var x, out var y, out var width, out var height);
            var parent = WinRT.Interop.WindowNative.GetWindowHandle(App.Shell);
            var mpv = await MpvPlaybackSession.StartAsync(
                parent,
                x,
                y,
                width,
                height,
                session.Url,
                App.StorageRoot,
                App.Store.State.Settings.HardwareDecoding,
                cts.Token);

            if (generation != _generation || cts.IsCancellationRequested)
            {
                await mpv.DisposeAsync();
                return;
            }

            if (!App.Store.State.Settings.AutoPlay)
            {
                await mpv.SetPausedAsync(true);
            }

            _mpv = mpv;
            LoadingTitle.Text = "正在缓冲画面…";
            LoadingDetail.Text = $"文件：{Path.GetFileName(session.FileName)}\nmpv 正在读取片源，请稍候…";

            App.Store.RecordPlayback(new HistoryRecord
            {
                MediaId = request.Media.Id,
                SourceId = request.Source.Id,
                SourceLabel = request.Source.SourceLabel,
                ProviderName = request.Source.ProviderName,
                SizeText = request.Source.SizeText,
                Season = request.Season,
                Episode = request.Episode,
                WatchedAt = DateTimeOffset.Now,
            });

            StartTimer(generation, cts.Token);
        }
        catch (OperationCanceledException)
        {
            // Navigating away or starting another source cancels the setup.
        }
        catch (Exception ex)
        {
            if (generation == _generation)
            {
                ShowPlaybackError(ex.Message);
            }
        }
    }

    private void ApplyTorrentStatus(TorrentStatus status)
    {
        if (_hasFirstFrame)
        {
            return;
        }

        LoadingTitle.Text = status.Stage switch
        {
            "metadata" => "正在获取种子元数据…",
            "file" => "正在准备视频文件…",
            "ready" => "正在启动播放器…",
            _ => "正在准备片源…",
        };
        LoadingDetail.Text = $"{status.Message}\n已连接 {status.Connections} 个节点 · 下载 {FormatRate(status.BytesPerSecond)} · 缓存 {status.Percent:0.0}%";
    }

    private void StartTimer(int generation, CancellationToken token)
    {
        _timer?.Stop();
        _timer = DispatcherQueue.CreateTimer();
        _timer.Interval = TimeSpan.FromMilliseconds(500);
        _timer.IsRepeating = true;
        _timer.Tick += async (_, _) => await PollPlaybackAsync(generation, token);
        _timer.Start();
    }

    private async Task PollPlaybackAsync(int generation, CancellationToken token)
    {
        if (generation != _generation)
        {
            return;
        }

        var mpv = _mpv;
        if (mpv is null)
        {
            return;
        }

        try
        {
            await mpv.RefreshAsync(token);
        }
        catch (OperationCanceledException)
        {
            return;
        }

        if (generation != _generation || !ReferenceEquals(mpv, _mpv))
        {
            return;
        }

        if (mpv.HasExited && !mpv.Ended)
        {
            _timer?.Stop();
            await StopCurrentAsync();
            if (generation == _generation)
            {
                ShowPlaybackError(_hasFirstFrame
                    ? "播放器意外退出。片源可能无法解码，或网络连接已经中断。"
                    : "mpv 已退出，还没有开始播放。这个片源可能无法解码，或连接已经中断。");
            }

            return;
        }

        var duration = mpv.Duration;
        var position = mpv.Position;

        if (!_draggingSlider)
        {
            _updatingSlider = true;
            try
            {
                SeekSlider.Maximum = Math.Max(1, duration);
                SeekSlider.Value = Math.Clamp(position, 0, Math.Max(1, duration));
            }
            finally
            {
                _updatingSlider = false;
            }
        }

        TimeText.Text = $"{FormatTime(position)} / {FormatTime(duration)}";
        PlayPauseIcon.Glyph = mpv.IsPaused || mpv.Ended ? PlayGlyph : PauseGlyph;

        if (position > 0.05 || duration > 0)
        {
            MarkPlaying();
        }

        var snapshot = _torrentSession?.Snapshot();
        if (snapshot is not null)
        {
            StatusText.Text = mpv.Ended
                ? "播放结束 · 点击播放可从开头重播。"
                : $"P2P 边下边播 · {snapshot.Connections} 个连接 · {FormatRate(snapshot.BytesPerSecond)} · 缓存 {snapshot.Percent:0.0}%";
            if (!_hasFirstFrame)
            {
                LoadingDetail.Text = $"{snapshot.Message}\n已连接 {snapshot.Connections} 个节点 · 下载 {FormatRate(snapshot.BytesPerSecond)} · 缓存 {snapshot.Percent:0.0}%";
            }
        }
    }

    private void MarkPlaying()
    {
        if (_hasFirstFrame)
        {
            return;
        }

        _hasFirstFrame = true;
        LoadingLayer.Visibility = Visibility.Collapsed;
        PlayPauseButton.IsEnabled = true;
        SeekSlider.IsEnabled = true;
    }

    private void ShowPlaybackError(string message)
    {
        _lastError = message;
        LoadingLayer.Visibility = Visibility.Visible;
        LoadingRing.IsActive = false;
        LoadingTitle.Text = "无法开始播放";
        LoadingDetail.Text = message;
        RetryButton.Visibility = Visibility.Visible;
        PlayPauseButton.IsEnabled = false;
        SeekSlider.IsEnabled = false;
        StatusText.Text = "播放失败";
        App.Log("Player error: " + message);
    }

    private void StartSeekTimer()
    {
        _seekTimer ??= DispatcherQueue.CreateTimer();
        _seekTimer.Interval = TimeSpan.FromMilliseconds(250);
        _seekTimer.IsRepeating = false;
        _seekTimer.Tick -= SeekTimer_Tick;
        _seekTimer.Tick += SeekTimer_Tick;
        _seekTimer.Stop();
        _seekTimer.Start();
    }

    private async void SeekTimer_Tick(DispatcherQueueTimer sender, object args)
    {
        var mpv = _mpv;
        if (mpv is null)
        {
            return;
        }

        try
        {
            await mpv.SeekAsync(_pendingSeek);
        }
        catch
        {
            // The page may be navigating away while the seek is in flight.
        }
    }

    private void SeekSlider_ValueChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_updatingSlider || _mpv is null)
        {
            return;
        }

        _pendingSeek = e.NewValue;
        StartSeekTimer();
    }

    private void SeekSlider_PointerPressed(object sender, PointerRoutedEventArgs e)
    {
        _draggingSlider = true;
    }

    private void SeekSlider_PointerReleased(object sender, PointerRoutedEventArgs e)
    {
        _draggingSlider = false;
        if (_mpv is null)
        {
            return;
        }

        _pendingSeek = SeekSlider.Value;
        _seekTimer?.Stop();
        _ = _mpv.SeekAsync(_pendingSeek);
    }

    private async void PlayPause_Click(object sender, RoutedEventArgs e)
    {
        var mpv = _mpv;
        if (mpv is null)
        {
            return;
        }

        await mpv.TogglePauseAsync();
        PlayPauseIcon.Glyph = mpv.IsPaused || mpv.Ended ? PlayGlyph : PauseGlyph;
    }

    private void VideoHost_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (_mpv is not null && TryGetVideoBounds(out var x, out var y, out var width, out var height))
        {
            _mpv.UpdateBounds(x, y, width, height);
        }
    }

    private async Task<bool> WaitForVideoBoundsAsync(CancellationToken token)
    {
        for (var i = 0; i < 20; i++)
        {
            if (TryGetVideoBounds(out _, out _, out _, out _))
            {
                return true;
            }

            await Task.Delay(100, token);
        }

        return false;
    }

    private bool TryGetVideoBounds(out int x, out int y, out int width, out int height)
    {
        x = y = width = height = 0;
        if (VideoHost.XamlRoot is null || VideoHost.ActualWidth < 2 || VideoHost.ActualHeight < 2)
        {
            return false;
        }

        var transform = VideoHost.TransformToVisual(null);
        var point = transform.TransformPoint(new Point(0, 0));
        var scale = VideoHost.XamlRoot.RasterizationScale;
        x = (int)Math.Round(point.X * scale);
        y = (int)Math.Round(point.Y * scale);
        width = (int)Math.Round(VideoHost.ActualWidth * scale);
        height = (int)Math.Round(VideoHost.ActualHeight * scale);
        return width > 0 && height > 0;
    }

    private async Task StopCurrentAsync()
    {
        _timer?.Stop();
        _seekTimer?.Stop();

        var mpv = _mpv;
        _mpv = null;
        if (mpv is not null)
        {
            try { await mpv.DisposeAsync(); } catch { }
        }

        var torrent = _torrentSession;
        _torrentSession = null;
        if (torrent is not null)
        {
            try { await torrent.DisposeAsync(); } catch { }
        }
    }

    private void Back_Click(object sender, RoutedEventArgs e) => App.Shell.GoBack("home");

    private void ChooseSource_Click(object sender, RoutedEventArgs e)
    {
        if (_request is not null)
        {
            App.Shell.Navigate("detail", _request.Media.Id);
        }
    }

    private async void RetryButton_Click(object sender, RoutedEventArgs e)
    {
        if (_request is not null)
        {
            await StartPlaybackAsync(_request);
        }
    }

    private static string FormatRate(double bytesPerSecond) =>
        bytesPerSecond >= 1024 * 1024
            ? $"{bytesPerSecond / 1024 / 1024:0.0} MB/s"
            : $"{bytesPerSecond / 1024:0} KB/s";

    private static string FormatTime(double seconds)
    {
        if (double.IsNaN(seconds) || double.IsInfinity(seconds) || seconds <= 0)
        {
            return "0:00";
        }

        var time = TimeSpan.FromSeconds(seconds);
        return time.TotalHours >= 1
            ? $"{(int)time.TotalHours}:{time.Minutes:00}:{time.Seconds:00}"
            : $"{time.Minutes}:{time.Seconds:00}";
    }

    internal bool HasFirstFrameForSmoke => _hasFirstFrame;

    internal bool IsPlayingForSmoke => _mpv is not null && !_mpv.HasExited && _hasFirstFrame;

    internal double PositionForSmoke => _mpv?.Position ?? 0;

    internal double DurationForSmoke => _mpv?.Duration ?? 0;

    internal string StatusForSmoke => StatusText.Text;

    internal string? ErrorForSmoke => _lastError;
}
