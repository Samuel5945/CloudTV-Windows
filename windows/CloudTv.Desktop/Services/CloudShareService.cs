using System.Net;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using CloudTv.Desktop.Models;

namespace CloudTv.Desktop.Services;

/// <summary>
/// Resolves public share links anonymously (no account cookie) into a file list.
/// Quark and Aliyun are implemented with the same web endpoints the Android
/// client uses. Baidu share parsing and account login / transfer are not here.
/// </summary>
public static class CloudShareService
{
    private static readonly HttpClient Http = CreateClient();
    private static readonly HashSet<string> VideoExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".mkv", ".mp4", ".m4v", ".ts", ".m2ts", ".avi", ".mov", ".webm", ".wmv",
    };

    private const string DesktopUserAgent =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

    private static HttpClient CreateClient()
    {
        var handler = new HttpClientHandler { AutomaticDecompression = DecompressionMethods.All };
        return new HttpClient(handler) { Timeout = TimeSpan.FromSeconds(25) };
    }

    public static async Task<IReadOnlyList<CloudShareFile>> ListFilesAsync(
        CloudShare share,
        CancellationToken token = default)
    {
        return share.Provider switch
        {
            "quark" => await ListQuarkAsync(share, token),
            "aliyun" => await ListAliyunAsync(share, token),
            "baidu" => await BaiduShareService.ListFilesAsync(share, token),
            _ => throw new NotSupportedException("这个网盘分享的文件解析尚未接入。"),
        };
    }

    private static async Task<List<CloudShareFile>> ListQuarkAsync(CloudShare share, CancellationToken token)
    {
        var shareId = GetShareId(share.Url, "quark");
        var password = GetPassword(share);
        const string referer = "https://pan.quark.cn/";

        var tokenJson = await PostJsonAsync(
            "https://drive.quark.cn/1/clouddrive/share/sharepage/token?pr=ucpro&fr=pc",
            new { pwd_id = shareId, passcode = password },
            new Dictionary<string, string> { ["Referer"] = referer },
            token);
        var stoken = TryGetString(tokenJson.RootElement, "data", "stoken")
                     ?? throw new InvalidOperationException("夸克网盘没有返回分享 token（可能分享已失效或提取码错误）。");

        var files = new List<CloudShareFile>();
        var queue = new Queue<(string Fid, string Path)>();
        queue.Enqueue(("0", string.Empty));
        var visited = 0;

        while (queue.Count > 0 && visited < 14)
        {
            token.ThrowIfCancellationRequested();
            var (parent, path) = queue.Dequeue();
            visited++;
            var url = "https://drive.quark.cn/1/clouddrive/share/sharepage/detail?pr=ucpro&fr=pc" +
                      "&pwd_id=" + Uri.EscapeDataString(shareId) +
                      "&stoken=" + Uri.EscapeDataString(stoken) +
                      "&pdir_fid=" + Uri.EscapeDataString(parent) +
                      "&force=0&_page=1&_size=100&_sort=" +
                      Uri.EscapeDataString("file_type:asc,file_name:asc");
            var detail = await GetJsonAsync(url, new Dictionary<string, string> { ["Referer"] = referer }, token);
            if (!detail.RootElement.TryGetProperty("data", out var data) ||
                !data.TryGetProperty("list", out var list) ||
                list.ValueKind != JsonValueKind.Array)
            {
                continue;
            }

            foreach (var item in list.EnumerateArray())
            {
                var name = ReadString(item, "file_name") ?? string.Empty;
                var fid = ReadString(item, "fid") ?? string.Empty;
                if (fid.Length == 0 || name.Length == 0)
                {
                    continue;
                }

                var isDirectory = item.TryGetProperty("dir", out var dir) && dir.ValueKind == JsonValueKind.True;
                if (isDirectory)
                {
                    if (visited < 14)
                    {
                        queue.Enqueue((fid, path + name + "/"));
                    }

                    continue;
                }

                var size = item.TryGetProperty("size", out var sizeElement) && sizeElement.TryGetInt64(out var sizeValue)
                    ? sizeValue
                    : 0;
                if (IsVideo(name) && size > 5 * 1024 * 1024)
                {
                    files.Add(new CloudShareFile
                    {
                        Name = name,
                        Provider = "quark",
                        Path = path,
                        Size = size,
                        Fid = fid,
                        FidToken = ReadString(item, "share_fid_token"),
                        ParentId = parent,
                        Share = share,
                    });
                }
            }
        }

        return files.OrderByDescending(file => file.Size).Take(80).ToList();
    }

    private static async Task<List<CloudShareFile>> ListAliyunAsync(CloudShare share, CancellationToken token)
    {
        var shareId = GetShareId(share.Url, "aliyun");
        var password = GetPassword(share);
        var headers = new Dictionary<string, string>
        {
            ["Referer"] = "https://www.alipan.com/",
            ["X-Canary"] = "client=web,app=share,version=v2.3.1",
        };

        var tokenJson = await PostJsonAsync(
            "https://api.alipan.com/v2/share_link/get_share_token",
            new { share_id = shareId, share_pwd = password },
            headers,
            token);
        var shareToken = ReadString(tokenJson.RootElement, "share_token")
                         ?? throw new InvalidOperationException("阿里云盘没有返回分享 token（可能分享已失效或提取码错误）。");
        headers["X-Share-Token"] = shareToken;

        var files = new List<CloudShareFile>();
        var queue = new Queue<(string Parent, string Path)>();
        queue.Enqueue(("root", string.Empty));
        var visited = 0;

        while (queue.Count > 0 && visited < 14)
        {
            token.ThrowIfCancellationRequested();
            var (parent, path) = queue.Dequeue();
            visited++;
            var marker = string.Empty;
            for (var page = 0; page < 3; page++)
            {
                var listJson = await PostJsonAsync(
                    "https://api.alipan.com/adrive/v3/file/list",
                    new
                    {
                        share_id = shareId,
                        parent_file_id = parent,
                        limit = 100,
                        order_by = "name",
                        order_direction = "ASC",
                        marker,
                    },
                    headers,
                    token);

                if (!listJson.RootElement.TryGetProperty("items", out var items) ||
                    items.ValueKind != JsonValueKind.Array)
                {
                    break;
                }

                foreach (var item in items.EnumerateArray())
                {
                    var name = ReadString(item, "name") ?? string.Empty;
                    var fid = ReadString(item, "file_id") ?? string.Empty;
                    if (fid.Length == 0 || name.Length == 0)
                    {
                        continue;
                    }

                    var isDirectory = string.Equals(ReadString(item, "type"), "folder", StringComparison.OrdinalIgnoreCase);
                    if (isDirectory)
                    {
                        if (visited < 14)
                        {
                            queue.Enqueue((fid, path + name + "/"));
                        }

                        continue;
                    }

                    var size = item.TryGetProperty("size", out var sizeElement) && sizeElement.TryGetInt64(out var sizeValue)
                        ? sizeValue
                        : 0;
                    if (IsVideo(name) && size > 5 * 1024 * 1024)
                    {
                        files.Add(new CloudShareFile
                        {
                            Name = name,
                            Provider = "aliyun",
                            Path = path,
                            Size = size,
                            Fid = fid,
                            ParentId = parent,
                            Share = share,
                        });
                    }
                }

                marker = ReadString(listJson.RootElement, "next_marker") ?? string.Empty;
                if (marker.Length == 0)
                {
                    break;
                }
            }
        }

        return files.OrderByDescending(file => file.Size).Take(80).ToList();
    }

    private static async Task<JsonDocument> PostJsonAsync(
        string url,
        object body,
        Dictionary<string, string> headers,
        CancellationToken token)
    {
        using var request = new HttpRequestMessage(HttpMethod.Post, url);
        request.Content = new StringContent(JsonSerializer.Serialize(body), Encoding.UTF8, "application/json");
        ApplyHeaders(request, headers);
        using var response = await Http.SendAsync(request, token);
        var text = await response.Content.ReadAsStringAsync(token);
        if (!response.IsSuccessStatusCode)
        {
            throw new InvalidOperationException($"网盘 API 返回 {(int)response.StatusCode}：{Shorten(text)}");
        }

        return JsonDocument.Parse(text);
    }

    private static async Task<JsonDocument> GetJsonAsync(
        string url,
        Dictionary<string, string> headers,
        CancellationToken token)
    {
        using var request = new HttpRequestMessage(HttpMethod.Get, url);
        ApplyHeaders(request, headers);
        using var response = await Http.SendAsync(request, token);
        var text = await response.Content.ReadAsStringAsync(token);
        if (!response.IsSuccessStatusCode)
        {
            throw new InvalidOperationException($"网盘 API 返回 {(int)response.StatusCode}：{Shorten(text)}");
        }

        return JsonDocument.Parse(text);
    }

    private static void ApplyHeaders(HttpRequestMessage request, Dictionary<string, string> headers)
    {
        request.Headers.TryAddWithoutValidation("User-Agent", DesktopUserAgent);
        request.Headers.Accept.ParseAdd("application/json");
        foreach (var (key, value) in headers)
        {
            request.Headers.TryAddWithoutValidation(key, value);
        }
    }

    private static bool IsVideo(string name)
    {
        var extension = Path.GetExtension(name);
        return extension.Length > 0 && VideoExtensions.Contains(extension);
    }

    private static string ReadString(JsonElement element, string property) =>
        element.TryGetProperty(property, out var value) && value.ValueKind == JsonValueKind.String
            ? value.GetString() ?? string.Empty
            : string.Empty;

    private static string? TryGetString(JsonElement root, params string[] path)
    {
        var current = root;
        foreach (var segment in path)
        {
            if (!current.TryGetProperty(segment, out current))
            {
                return null;
            }
        }

        return current.ValueKind == JsonValueKind.String ? current.GetString() : null;
    }

    private static string GetShareId(string url, string provider)
    {
        if (!Uri.TryCreate(url, UriKind.Absolute, out var uri))
        {
            throw new InvalidOperationException("分享链接格式不正确。");
        }

        var segments = uri.AbsolutePath.Split('/', StringSplitOptions.RemoveEmptyEntries);
        var shareIndex = Array.FindIndex(segments, segment => segment == "s");
        if (shareIndex < 0 || shareIndex + 1 >= segments.Length)
        {
            throw new InvalidOperationException($"无法从{(provider == "quark" ? "夸克网盘" : "阿里云盘")}链接中取出分享 ID。");
        }

        return Uri.UnescapeDataString(segments[shareIndex + 1]);
    }

    private static string GetPassword(CloudShare share)
    {
        if (!string.IsNullOrWhiteSpace(share.Password))
        {
            return share.Password.Trim();
        }

        if (!Uri.TryCreate(share.Url, UriKind.Absolute, out var uri))
        {
            return string.Empty;
        }

        foreach (var pair in uri.Query.TrimStart('?').Split('&', StringSplitOptions.RemoveEmptyEntries))
        {
            var parts = pair.Split('=', 2);
            if (parts.Length == 2 &&
                (parts[0].Equals("pwd", StringComparison.OrdinalIgnoreCase) ||
                 parts[0].Equals("passcode", StringComparison.OrdinalIgnoreCase)))
            {
                return Uri.UnescapeDataString(parts[1]);
            }
        }

        return string.Empty;
    }

    private static string Shorten(string text) =>
        text.Length <= 180 ? text : text[..180] + "…";
}
