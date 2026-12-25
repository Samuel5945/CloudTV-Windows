using CloudTv.Desktop.Models;
using MonoTorrent;
using MonoTorrent.Client;
using System.Text.RegularExpressions;

namespace CloudTv.Desktop.Services;

public sealed record TorrentStatus(
    string Stage,
    string Message,
    double Percent = 0,
    double BytesPerSecond = 0,
    int Connections = 0,
    long DownloadedBytes = 0,
    long TotalBytes = 0,
    string? FileName = null);

/// <summary>
/// Real P2P playback backend: MonoTorrent fetches the selected torrent's
/// metadata, marks the chosen video file as high priority, exposes a seekable
/// stream, and RangeHttpServer serves it to mpv over a token-protected loopback URL.
/// </summary>
public sealed class TorrentStreamService : IAsyncDisposable
{
    public static TorrentStreamService Shared { get; } = new();

    private static readonly HashSet<string> VideoExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".mkv", ".mp4", ".avi", ".mov", ".m4v", ".webm", ".ts", ".m2ts", ".mpg", ".mpeg", ".wmv",
    };

    private readonly SemaphoreSlim _gate = new(1, 1);
    private ClientEngine? _engine;
    private string _cacheRoot = string.Empty;
    private TorrentSession? _current;
    private bool _disposed;

    internal TorrentSession? Current => _current;

    internal void ClearCurrent() => _current = null;

    public async Task<TorrentSession> StartAsync(
        MediaItem item,
        SourceCandidate source,
        int season,
        int episode,
        string cacheRoot,
        IProgress<TorrentStatus> progress,
        CancellationToken token)
    {
        if (string.IsNullOrWhiteSpace(source.InfoHash) && string.IsNullOrWhiteSpace(source.MagnetUri))
        {
            throw new InvalidOperationException("这个片源没有可用的磁力链接。");
        }

        await _gate.WaitAsync(token);
        try
        {
            if (_disposed)
            {
                throw new ObjectDisposedException(nameof(TorrentStreamService));
            }

            _cacheRoot = cacheRoot;
            var engine = GetEngine(cacheRoot);
            if (_current is not null)
            {
                var old = _current;
                _current = null;
                try { await old.DisposeAsync(); } catch { /* the old session is already going away */ }
            }

            MagnetLink? magnet = null;
            if (!string.IsNullOrWhiteSpace(source.MagnetUri) && MagnetLink.TryParse(source.MagnetUri, out var parsed))
            {
                magnet = parsed;
            }
            else if (!string.IsNullOrWhiteSpace(source.InfoHash))
            {
                magnet = new MagnetLink(InfoHash.FromHex(source.InfoHash), source.FileName);
            }

            if (magnet is null)
            {
                throw new InvalidOperationException("无法解析这个片源的磁力链接。");
            }

            var workDirectory = Path.Combine(cacheRoot, "torrents", source.InfoHash.ToLowerInvariant());
            Directory.CreateDirectory(workDirectory);
            App.Log($"Torrent start hash={source.InfoHash} fileIdx={source.FileIndex?.ToString() ?? "auto"} origin={source.Origin} trackers={magnet.AnnounceUrls.Count}");

            TorrentManager? manager = null;
            Stream? stream = null;
            RangeHttpServer? server = null;
            try
            {
                manager = await engine.AddStreamingAsync(magnet, workDirectory);
                await manager.StartAsync();

                using var metadataCts = CancellationTokenSource.CreateLinkedTokenSource(token);
                metadataCts.CancelAfter(TimeSpan.FromSeconds(60));
                var metadataTask = manager.WaitForMetadataAsync(metadataCts.Token);
                progress.Report(Status(manager, "metadata", "正在向节点获取种子元数据…"));

                var lastLog = DateTime.UtcNow;
                while (!metadataTask.IsCompleted)
                {
                    await Task.WhenAny(metadataTask, Task.Delay(500, token));
                    token.ThrowIfCancellationRequested();
                    progress.Report(Status(manager, "metadata",
                        $"正在向节点获取种子元数据… 已连接 {manager.OpenConnections} 个节点"));
                    if (DateTime.UtcNow - lastLog > TimeSpan.FromSeconds(15))
                    {
                        lastLog = DateTime.UtcNow;
                        App.Log($"Torrent metadata wait: state={manager.State} connections={manager.OpenConnections} rate={manager.Monitor.DownloadRate:0} dht={_engine?.Dht?.State}");
                    }
                }

                try
                {
                    await metadataTask;
                }
                catch (OperationCanceledException) when (!token.IsCancellationRequested)
                {
                    App.Log($"Torrent metadata timeout: state={manager.State} connections={manager.OpenConnections} download={manager.Monitor.DownloadRate:0}");
                    throw new TimeoutException("获取种子元数据超时（60 秒）。可能暂时没有可用节点，点「重试」或换一个片源试试。");
                }

                token.ThrowIfCancellationRequested();
                App.Log($"Torrent metadata OK: name={manager.Torrent?.Name} files={manager.Files.Count}");
                progress.Report(Status(manager, "metadata", "已获取种子元数据，正在选择视频文件…"));

                var chosen = ChooseVideoFile(manager.Files, source.FileIndex, item.IsSeries, season, episode);
                if (chosen is null)
                {
                    throw new InvalidOperationException("这个种子里没有找到可播放的视频文件。");
                }

                foreach (var file in manager.Files)
                {
                    await manager.SetFilePriorityAsync(file, ReferenceEquals(file, chosen) ? Priority.High : Priority.DoNotDownload);
                }

                progress.Report(Status(manager, "file", $"正在准备文件：{Path.GetFileName(chosen.Path)}"));
                var streamProvider = manager.StreamProvider
                                     ?? throw new InvalidOperationException("这个种子没有启用流式读取。");
                stream = await streamProvider.CreateStreamAsync(chosen, prebuffer: false, token);
                server = new RangeHttpServer(stream, chosen.Path);
                var session = new TorrentSession(this, manager, chosen.Path, chosen.Length, server, stream);
                _current = session;
                manager = null;
                stream = null;
                server = null;
                progress.Report(session.Snapshot("ready", "片源已就绪，正在启动播放器…"));
                return session;
            }
            catch
            {
                if (server is not null)
                {
                    try { await server.DisposeAsync(); } catch { }
                }

                stream?.Dispose();
                if (manager is not null)
                {
                    try { await manager.StopAsync(); } catch { }
                    try { await engine.RemoveAsync(manager); } catch { }
                }

                throw;
            }
        }
        finally
        {
            _gate.Release();
        }
    }

    private ClientEngine GetEngine(string cacheRoot)
    {
        if (_engine is not null)
        {
            return _engine;
        }

        var engineCache = Path.Combine(cacheRoot, ".engine");
        Directory.CreateDirectory(engineCache);
        var settings = new EngineSettingsBuilder
        {
            AllowPortForwarding = false,
            // Keep this aligned with tools/TorrentProbe, which reliably resolves
            // metadata from a cold cache: no persisted DHT/fast-resume state and
            // no upload cap. (Auto-resume can be reintroduced after it is tested.)
            AutoSaveLoadDhtCache = false,
            AutoSaveLoadFastResume = false,
            AutoSaveLoadMagnetLinkMetadata = false,
            CacheDirectory = engineCache,
        }.ToSettings();
        _engine = new ClientEngine(settings);
        return _engine;
    }

    private static ITorrentManagerFile? ChooseVideoFile(
        IList<ITorrentManagerFile> files,
        int? fileIndex,
        bool isSeries,
        int season,
        int episode)
    {
        if (fileIndex is >= 0 && fileIndex.Value < files.Count)
        {
            var hinted = files[fileIndex.Value];
            if (hinted.Length >= 5 * 1024 * 1024 && IsVideo(hinted.Path))
            {
                return hinted;
            }
        }

        var videos = files
            .Where(file => file.Length >= 5 * 1024 * 1024 && IsVideo(file.Path))
            .ToList();

        if (isSeries)
        {
            var episodePattern = $@"(?i)(?:s0*{season}[ ._\-]*e0*{episode}(?!\d)|(?:^|[^0-9]){season}x0*{episode}(?!\d))";
            var matching = videos.FirstOrDefault(file =>
                System.Text.RegularExpressions.Regex.IsMatch(Path.GetFileName(file.Path), episodePattern));
            if (matching is not null)
            {
                return matching;
            }
        }

        return videos
            .Where(file => !Regex.IsMatch(file.Path, @"(?i)(?:^|[.\s_\-\[\(])(trailer|teaser|sample)(?:[.\s_\]\)\-]|$)"))
            .OrderByDescending(file => file.Length)
            .FirstOrDefault()
            ?? videos.OrderByDescending(file => file.Length).FirstOrDefault();
    }

    private static bool IsVideo(string path) => VideoExtensions.Contains(Path.GetExtension(path));

    internal static TorrentStatus Status(TorrentManager manager, string stage, string message)
    {
        double percent = 0;
        double rate = 0;
        long downloaded = 0;
        var connections = 0;
        try
        {
            percent = manager.Progress;
            rate = manager.Monitor.DownloadRate;
            downloaded = (long)manager.Monitor.DataBytesReceived;
            connections = manager.OpenConnections;
        }
        catch
        {
            // The manager may be shutting down while a progress report is in flight.
        }

        return new TorrentStatus(stage, message, percent, rate, connections, downloaded);
    }

    internal async Task ReleaseAsync(TorrentManager manager)
    {
        if (_engine is null)
        {
            return;
        }

        try
        {
            await _engine.RemoveAsync(manager);
        }
        catch
        {
            // Removal is best-effort; the session is already stopped.
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        if (_current is not null)
        {
            try { await _current.DisposeAsync(); } catch { }
            _current = null;
        }

        if (_engine is not null)
        {
            try { await _engine.StopAllAsync(); } catch { }
            try { _engine.Dispose(); } catch { }
            _engine = null;
        }
    }
}

public sealed class TorrentSession : IAsyncDisposable
{
    private readonly TorrentStreamService _owner;
    private readonly TorrentManager _manager;
    private readonly Stream _sourceStream;
    private readonly RangeHttpServer _server;
    private int _disposed;

    internal TorrentSession(
        TorrentStreamService owner,
        TorrentManager manager,
        string fileName,
        long fileLength,
        RangeHttpServer server,
        Stream sourceStream)
    {
        _owner = owner;
        _manager = manager;
        FileName = fileName;
        FileLength = fileLength;
        _server = server;
        _sourceStream = sourceStream;
        Url = server.Url;
    }

    public string Url { get; }
    public string FileName { get; }
    public long FileLength { get; }

    public TorrentStatus Snapshot(string stage = "playing", string? message = null)
    {
        var status = TorrentStreamService.Status(_manager, stage, message ?? "正在播放（P2P 边下边播）");
        return status with
        {
            TotalBytes = FileLength,
            FileName = Path.GetFileName(FileName),
        };
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0)
        {
            return;
        }

        try { await _server.DisposeAsync(); } catch { }
        try { _sourceStream.Dispose(); } catch { }
        try
        {
            if (_manager.State != TorrentState.Stopped)
            {
                await _manager.StopAsync();
            }
        }
        catch
        {
            // Shutting down the torrent is best-effort.
        }

        await _owner.ReleaseAsync(_manager);
        if (ReferenceEquals(_owner.Current, this))
        {
            _owner.ClearCurrent();
        }
    }
}
