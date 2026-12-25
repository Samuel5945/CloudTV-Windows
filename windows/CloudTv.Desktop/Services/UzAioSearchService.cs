using System.Net;
using System.Text.RegularExpressions;
using CloudTv.Desktop.Models;

namespace CloudTv.Desktop.Services;

/// <summary>
/// Fetches uzVideo-style aggregator sites (MacCMS templates) with a real
/// WebView2 window so Cloudflare / JS challenges are handled by the browser.
/// 欧歌 is the first site wired in; more template sites can be added to Sites.
/// </summary>
public static class UzAioSearchService
{
    private sealed record Site(string Name, string BaseUrl);
    private sealed record DetailLink(string Url, string Title);

    private static readonly Site[] Sites =
    [
        new("欧歌", "https://woog.nxog.eu.org"),
    ];

    private static readonly Regex AnchorRegex = new(
        "<a\\b[^>]*href=\"([^\"]+)\"[^>]*title=\"([^\"]+)\"",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    private static readonly Regex DetailReadyIsEquivalentTo =
        new(@"\/vod\/detail\/", RegexOptions.IgnoreCase | RegexOptions.Compiled);

    private const string DetailReadyScript =
        "(document.body && (document.body.innerText.includes('pan.baidu.com') || " +
        "document.body.innerText.includes('pan.quark.cn') || " +
        "document.body.innerText.includes('alipan.com') || " +
        "document.body.innerText.includes('aliyundrive.com'))) === true";

    public static async Task<IReadOnlyList<CloudShare>> SearchAsync(
        string keyword,
        CancellationToken token = default)
    {
        var shares = new List<CloudShare>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var site in Sites)
        {
            WebFetchWindow? window = null;
            try
            {
                window = new WebFetchWindow();
                window.Activate();
                await Task.Delay(400, token);
                var searchUrl =
                    site.BaseUrl + "/index.php/vod/search/page/1/wd/" +
                    Uri.EscapeDataString(keyword) + ".html";
                var searchHtml = await window.FetchHtmlAsync(searchUrl, token: token);
                var details = ParseSearchResults(searchHtml, site.BaseUrl, keyword);
                foreach (var detail in details.Take(3))
                {
                    token.ThrowIfCancellationRequested();
                    var html = await window.FetchHtmlAsync(detail.Url, DetailReadyScript, token);
                    foreach (var share in ParseShareLinks(html, site.Name, detail.Title))
                    {
                        if (seen.Add(share.Url))
                        {
                            shares.Add(share);
                        }
                    }
                }

                App.Log($"UzAio {site.Name}: details={details.Count} shares={shares.Count}");
            }
            catch (OperationCanceledException)
            {
                throw;
            }
            catch (Exception ex)
            {
                App.Log($"UzAio {site.Name} failed: {ex.Message}");
            }
            finally
            {
                try { window?.Close(); } catch { }
            }
        }

        return shares;
    }

    private static IReadOnlyList<DetailLink> ParseSearchResults(string html, string baseUrl, string keyword)
    {
        var uri = new Uri(baseUrl);
        var links = new List<DetailLink>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (Match match in AnchorRegex.Matches(html))
        {
            var href = WebUtility.HtmlDecode(match.Groups[1].Value);
            if (!DetailReadyIsEquivalentTo.IsMatch(href) || !seen.Add(href))
            {
                continue;
            }

            var title = WebUtility.HtmlDecode(match.Groups[2].Value).Trim();
            links.Add(new DetailLink(new Uri(uri, href).ToString(), title));
        }

        return links
            .OrderByDescending(link => link.Title.Contains(keyword, StringComparison.OrdinalIgnoreCase))
            .Take(5)
            .ToList();
    }

    private static IEnumerable<CloudShare> ParseShareLinks(string html, string siteName, string title)
    {
        var decoded = WebUtility.HtmlDecode(html);
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (Match match in Regex.Matches(decoded, "https?://[^\"'\\s<>\\\\]+"))
        {
            var raw = match.Value.TrimEnd('.', ',', ';', ')', ']', '}');
            if (!Uri.TryCreate(raw, UriKind.Absolute, out var uri) || !seen.Add(raw))
            {
                continue;
            }

            var provider = uri.Host.ToLowerInvariant() switch
            {
                "pan.baidu.com" or "yun.baidu.com" => "baidu",
                "pan.quark.cn" => "quark",
                "alipan.com" or "www.alipan.com" or "aliyundrive.com" or "www.aliyundrive.com" => "aliyun",
                _ => null,
            };
            if (provider is null || !uri.AbsolutePath.Contains("/s/", StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            var password = string.Empty;
            foreach (var pair in uri.Query.TrimStart('?').Split('&', StringSplitOptions.RemoveEmptyEntries))
            {
                var parts = pair.Split('=', 2);
                if (parts.Length == 2 &&
                    (parts[0].Equals("pwd", StringComparison.OrdinalIgnoreCase) ||
                     parts[0].Equals("passcode", StringComparison.OrdinalIgnoreCase)))
                {
                    password = Uri.UnescapeDataString(parts[1]);
                }
            }

            if (password.Length == 0)
            {
                var context = decoded.Substring(Math.Max(0, match.Index - 120),
                    Math.Min(300, decoded.Length - Math.Max(0, match.Index - 120)));
                var passwordMatch = Regex.Match(context, "(?:提取码|密码|访问码)\\s*[:：=]?\\s*([A-Za-z0-9]{4})");
                if (passwordMatch.Success)
                {
                    password = passwordMatch.Groups[1].Value;
                }
            }

            yield return new CloudShare
            {
                Provider = provider,
                Url = raw,
                Password = password,
                Note = title,
                Source = siteName,
            };
        }
    }
}
