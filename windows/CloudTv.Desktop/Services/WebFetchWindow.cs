using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.Web.WebView2.Core;
using Windows.Graphics;

namespace CloudTv.Desktop.Services;

/// <summary>
/// Small visible WebView2 window used to fetch pages that reject direct HTTP
/// clients (Cloudflare / JS-rendered uzVideo aggregator sites). It reuses a
/// persistent cookie jar under StorageRoot\webview2-uz.
/// </summary>
public sealed class WebFetchWindow : Window
{
    private readonly WebView2 _browser = new();
    private bool _initialized;

    public WebFetchWindow()
    {
        Title = "CloudTV · 聚合搜索";
        Content = _browser;
        try
        {
            AppWindow.Resize(new SizeInt32(1200, 800));
        }
        catch
        {
            // Default size still works.
        }
    }

    private async Task EnsureAsync(CancellationToken token)
    {
        if (_initialized)
        {
            return;
        }

        var folder = Path.Combine(App.StorageRoot, "webview2-uz");
        Directory.CreateDirectory(folder);
        var environment = await CoreWebView2Environment.CreateWithOptionsAsync(null, folder, null);
        await _browser.EnsureCoreWebView2Async(environment);
        _initialized = true;
    }

    public async Task<string> FetchHtmlAsync(
        string url,
        string? readyScript = null,
        CancellationToken token = default)
    {
        await EnsureAsync(token);
        var completion = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        void OnCompleted(object? sender, CoreWebView2NavigationCompletedEventArgs args) =>
            completion.TrySetResult(args.IsSuccess);

        _browser.CoreWebView2.NavigationCompleted += OnCompleted;
        try
        {
            _browser.CoreWebView2.Navigate(url);
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
            timeout.CancelAfter(TimeSpan.FromSeconds(30));
            await completion.Task.WaitAsync(timeout.Token);

            // Give a JS challenge (Cloudflare) time to settle.
            var script = readyScript ?? "document.querySelectorAll('.module-search-item').length > 0";
            for (var attempt = 0; attempt < 24; attempt++)
            {
                var ready = await _browser.CoreWebView2.ExecuteScriptAsync(script);
                if (ready == "true" ||
                    (int.TryParse(ready, out var count) && count > 0))
                {
                    break;
                }

                await Task.Delay(700, token);
            }

            var htmlJson = await _browser.CoreWebView2.ExecuteScriptAsync(
                "document.documentElement.outerHTML");
            return JsonSerializer.Deserialize<string>(htmlJson) ?? string.Empty;
        }
        finally
        {
            _browser.CoreWebView2.NavigationCompleted -= OnCompleted;
        }
    }
}
