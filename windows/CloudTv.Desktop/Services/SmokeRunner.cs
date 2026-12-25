using System.Text.Encodings.Web;
using System.Text.Json;
using CloudTv.Desktop.Models;
using CloudTv.Desktop.Pages;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace CloudTv.Desktop.Services;

/// <summary>
/// Drives the prototype end-to-end with the real navigation and state code and
/// writes in-app screenshots plus a machine-readable report. Used only when the
/// process is started with "--smoke".
/// </summary>
public static class SmokeRunner
{
    private sealed record Check(string Name, bool Pass, string Detail);

    public static async Task RunAsync(MainWindow window, string outputDirectory)
    {
        Directory.CreateDirectory(outputDirectory);
        var checks = new List<Check>();
        var screenshots = new List<string>();
        var startedAt = DateTimeOffset.Now;

        await Task.Delay(1000);
        await ShotAsync(window, outputDirectory, "01-home.png", screenshots);

        if (window.RootFrameControl.Content is HomePage home)
        {
            home.ScrollForSmoke(540);
            await Task.Delay(650);
            await ShotAsync(window, outputDirectory, "02-home-catalogue.png", screenshots);
        }

        // Empty library states, before any interaction writes to the smoke profile.
        window.Navigate("favorites");
        await Task.Delay(550);
        await ShotAsync(window, outputDirectory, "15-empty-favorites.png", screenshots);
        window.Navigate("history");
        await Task.Delay(550);
        await ShotAsync(window, outputDirectory, "16-empty-history.png", screenshots);

        // Search: a title, then a filtered genre query, then an empty result.
        window.Navigate("search");
        await Task.Delay(500);
        (window.RootFrameControl.Content as SearchPage)?.SetQueryForSmoke("沙丘");
        await Task.Delay(500);
        var dune = App.Catalog.Search("沙丘");
        checks.Add(new Check(
            "搜索「沙丘」命中唯一作品",
            dune.Count == 1 && dune[0].Id == "dune-part-two",
            string.Join(",", dune.Select(item => item.Id))));
        await ShotAsync(window, outputDirectory, "03-search-dune.png", screenshots);

        window.Navigate("search", new SearchRequest("科幻", "movie"));
        await Task.Delay(650);
        var sciFi = App.Catalog.Search("科幻", "movie");
        checks.Add(new Check(
            "电影 + 科幻 过滤",
            sciFi.Count == 7 && sciFi.All(item => item.Kind == "movie" && item.Genres.Contains("科幻")),
            $"{sciFi.Count} results: {string.Join(",", sciFi.Select(item => item.Id))}"));
        await ShotAsync(window, outputDirectory, "04-search-filter.png", screenshots);

        window.Navigate("search");
        await Task.Delay(450);
        (window.RootFrameControl.Content as SearchPage)?.SetQueryForSmoke("不存在的片名xyz");
        await Task.Delay(500);
        checks.Add(new Check(
            "搜索空结果状态",
            App.Catalog.Search("不存在的片名xyz").Count == 0,
            "0 results"));
        await ShotAsync(window, outputDirectory, "05-search-empty.png", screenshots);

        // Detail + sources.
        window.Navigate("detail", "interstellar");
        await Task.Delay(850);
        var detail = window.RootFrameControl.Content as DetailPage;
        checks.Add(new Check(
            "详情页加载《星际穿越》",
            detail is not null && window.RootFrameControl.Content is DetailPage,
            detail is null ? "DetailPage was not the frame content" : "ok"));
        await ShotAsync(window, outputDirectory, "06-detail-top.png", screenshots);

        if (detail is not null)
        {
            detail.ScrollToSourcesForSmoke();
            await Task.Delay(750);
            var qualityOrder = detail.SourceIdsForSmoke;
            checks.Add(new Check(
                "画质优先：首个候选为 magnet-4k",
                qualityOrder.Count == 6 && qualityOrder[0] == "magnet-4k",
                string.Join(",", qualityOrder)));
            await ShotAsync(window, outputDirectory, "07-detail-sources.png", screenshots);

            detail.ToggleFavoriteForSmoke();
            await Task.Delay(400);
            checks.Add(new Check(
                "收藏《星际穿越》并持久化",
                App.Store.IsFavorite("interstellar") && App.Store.State.Favorites.Count == 1,
                $"favorites=[{string.Join(",", App.Store.State.Favorites)}]"));
            await ShotAsync(window, outputDirectory, "08-detail-favorited.png", screenshots);

            // Let the Inline InfoBar auto-dismiss before the sorting screenshot.
            await Task.Delay(2700);
            detail.SortBySeedersForSmoke();
            await Task.Delay(550);
            var seederOrder = detail.SourceIdsForSmoke;
            checks.Add(new Check(
                "做种数优先：两个磁力候选排在网盘候选之前",
                seederOrder.Count == 6
                && seederOrder[0].StartsWith("magnet-", StringComparison.Ordinal)
                && seederOrder[1].StartsWith("magnet-", StringComparison.Ordinal),
                string.Join(",", seederOrder)));
            await ShotAsync(window, outputDirectory, "09-detail-seeders.png", screenshots);

            detail.PlaySourceForSmoke("magnet-4k");
        }

        PlayerPage? player = null;
        var playerState = "none";
        uint videoWidth = 0;
        double position = 0;
        for (var i = 0; i < 40; i++)
        {
            await Task.Delay(250);
            player = window.RootFrameControl.Content as PlayerPage;
            if (player is null)
            {
                continue;
            }

            playerState = player.PlaybackStateForSmoke;
            videoWidth = player.NaturalVideoWidthForSmoke;
            position = player.PositionSecondsForSmoke;
            if (playerState == "Playing" && videoWidth > 0)
            {
                break;
            }
        }

        checks.Add(new Check(
            "演示片段进入 Playing",
            playerState == "Playing" && videoWidth > 0,
            $"state={playerState} videoWidth={videoWidth} position={position:0.0}s"));
        checks.Add(new Check(
            "播放记录写入历史",
            App.Store.State.History.Any(record =>
                record.MediaId == "interstellar" && record.SourceId == "magnet-4k"),
            $"history={App.Store.State.History.Count}"));
        await Task.Delay(1500);
        player?.ShowControlsForSmoke();
        await Task.Delay(800);
        await ShotAsync(window, outputDirectory, "10-player.png", screenshots);
        // Give an external harness a window in which the live player is visible.
        await Task.Delay(3000);

        window.Navigate("favorites");
        await Task.Delay(650);
        await ShotAsync(window, outputDirectory, "11-favorites.png", screenshots);
        window.Navigate("history");
        await Task.Delay(650);
        await ShotAsync(window, outputDirectory, "12-history.png", screenshots);
        window.Navigate("settings");
        await Task.Delay(650);
        await ShotAsync(window, outputDirectory, "13-settings.png", screenshots);

        if (window.RootFrameControl.Content is SettingsPage settings)
        {
            var hardwareBefore = settings.HardwareDecodingForSmoke;
            settings.ToggleHardwareForSmoke();
            await Task.Delay(350);
            var hardwareAfter = settings.HardwareDecodingForSmoke;
            checks.Add(new Check(
                "设置开关写入本机偏好",
                hardwareBefore && !hardwareAfter,
                $"HardwareDecoding {hardwareBefore} -> {hardwareAfter}"));
            settings.ToggleHardwareForSmoke();
            await Task.Delay(250);

            settings.ScrollForSmoke(520);
            await Task.Delay(650);
            await ShotAsync(window, outputDirectory, "14-settings-more.png", screenshots);
        }

        window.Navigate("home");
        await Task.Delay(700);
        if (window.RootFrameControl.Content is HomePage personalizedHome)
        {
            personalizedHome.ScrollForSmoke(380);
            await Task.Delay(650);
            await ShotAsync(window, outputDirectory, "17-home-personalized.png", screenshots);
        }

        var report = new
        {
            app = "CloudTV for Windows prototype 0.1.0",
            startedAt = startedAt.ToString("O"),
            completedAt = DateTimeOffset.Now.ToString("O"),
            catalog = new
            {
                items = App.Catalog.Items.Count,
                movies = App.Catalog.Movies.Count,
                series = App.Catalog.Series.Count,
                featured = App.Catalog.Featured.Count,
            },
            checks,
            screenshots,
            player = new
            {
                state = playerState,
                videoWidth,
                positionSeconds = Math.Round(position, 2),
            },
            favorites = App.Store.State.Favorites,
            history = App.Store.State.History.Select(record => new
            {
                record.MediaId,
                record.SourceId,
                watchedAt = record.WatchedAt.ToString("O"),
            }),
            passed = checks.All(check => check.Pass),
        };

        var options = new JsonSerializerOptions
        {
            WriteIndented = true,
            Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
        };
        await File.WriteAllTextAsync(
            Path.Combine(outputDirectory, "smoke-report.json"),
            JsonSerializer.Serialize(report, options));
    }

    private static async Task ShotAsync(
        MainWindow window,
        string outputDirectory,
        string fileName,
        List<string> screenshots)
    {
        await CaptureAsync(window, Path.Combine(outputDirectory, fileName));
        screenshots.Add(fileName);
    }

    public static async Task CaptureAsync(Window window, string path)
    {
        if (window.Content is not FrameworkElement root)
        {
            throw new InvalidOperationException("Window content is not a FrameworkElement.");
        }

        var bitmap = new RenderTargetBitmap();
        await bitmap.RenderAsync(root);
        var width = bitmap.PixelWidth;
        var height = bitmap.PixelHeight;
        if (width == 0 || height == 0)
        {
            throw new InvalidOperationException("RenderTargetBitmap returned an empty image.");
        }

        var pixels = await bitmap.GetPixelsAsync();
        var pixelBytes = new byte[pixels.Length];
        using (var pixelReader = DataReader.FromBuffer(pixels))
        {
            pixelReader.ReadBytes(pixelBytes);
        }

        using var stream = new InMemoryRandomAccessStream();
        var encoder = await BitmapEncoder.CreateAsync(BitmapEncoder.PngEncoderId, stream);
        encoder.SetPixelData(
            BitmapPixelFormat.Bgra8,
            BitmapAlphaMode.Premultiplied,
            (uint)width,
            (uint)height,
            96,
            96,
            pixelBytes);
        await encoder.FlushAsync();

        var png = new byte[(int)stream.Size];
        using (var pngReader = new DataReader(stream.GetInputStreamAt(0)))
        {
            await pngReader.LoadAsync((uint)stream.Size);
            pngReader.ReadBytes(png);
        }

        await File.WriteAllBytesAsync(path, png);
        App.Log($"Captured {Path.GetFileName(path)} {width}x{height} ({png.Length} bytes)");
    }
}
