using System.Net;
using System.Net.Http.Headers;

namespace CloudTv.Desktop.Services;

/// <summary>
/// A seekable Stream backed by HTTP Range requests (with Quark session headers).
/// It lets mpv read a Quark download URL from the existing localhost
/// RangeHttpServer, avoiding mpv/curl's TLS and signed-URL quirks.
/// </summary>
public sealed class HttpRangeStream : Stream
{
    private static readonly HttpClient Http = new(
        new HttpClientHandler
        {
            AutomaticDecompression = DecompressionMethods.None,
            AllowAutoRedirect = false,
        })
    {
        Timeout = Timeout.InfiniteTimeSpan,
    };

    private readonly string _url;
    private readonly string _cookie;
    private readonly string _referer;
    private readonly string _userAgent;
    private long _position;

    public HttpRangeStream(
        string url,
        long length,
        string cookie,
        string referer,
        string userAgent)
    {
        _url = url;
        Length = length;
        _cookie = cookie;
        _referer = referer;
        _userAgent = userAgent;
    }

    public override bool CanRead => true;
    public override bool CanSeek => true;
    public override bool CanWrite => false;
    public override long Length { get; }

    public override long Position
    {
        get => _position;
        set => _position = Math.Clamp(value, 0, Length);
    }

    public override int Read(byte[] buffer, int offset, int count) =>
        ReadAsync(buffer.AsMemory(offset, count)).AsTask().GetAwaiter().GetResult();

    public override async ValueTask<int> ReadAsync(
        Memory<byte> buffer,
        CancellationToken cancellationToken = default)
    {
        if (_position >= Length || buffer.Length == 0)
        {
            return 0;
        }

        var want = (int)Math.Min(buffer.Length, Length - _position);
        var url = _url;
        for (var hop = 0; hop < 5; hop++)
        {
            using var request = new HttpRequestMessage(HttpMethod.Get, url);
            request.Headers.Range = new RangeHeaderValue(_position, _position + want - 1);
            request.Headers.TryAddWithoutValidation("Referer", _referer);
            request.Headers.TryAddWithoutValidation("User-Agent", _userAgent);
            request.Headers.TryAddWithoutValidation("Cookie", _cookie);
            using var response = await Http.SendAsync(
                request, HttpCompletionOption.ResponseHeadersRead, cancellationToken);
            if ((int)response.StatusCode is >= 300 and < 400 && response.Headers.Location is { } location)
            {
                url = new Uri(new Uri(url), location).ToString();
                continue;
            }

            if (!response.IsSuccessStatusCode ||
                response.StatusCode is not (HttpStatusCode.PartialContent or HttpStatusCode.OK))
            {
                App.Log($"HttpRangeStream HTTP {(int)response.StatusCode} for range {_position}-{_position + want - 1}");
                throw new IOException($"网盘 CDN 返回 HTTP {(int)response.StatusCode}。");
            }

            await using var network = await response.Content.ReadAsStreamAsync(cancellationToken);
            var total = 0;
            while (total < want)
            {
                var read = await network.ReadAsync(buffer[total..want], cancellationToken);
                if (read == 0)
                {
                    break;
                }

                total += read;
            }

            _position += total;
            return total;
        }

        throw new IOException("网盘下载地址重定向次数过多。");
    }

    public override long Seek(long offset, SeekOrigin origin)
    {
        var target = origin switch
        {
            SeekOrigin.Begin => offset,
            SeekOrigin.Current => _position + offset,
            SeekOrigin.End => Length + offset,
            _ => throw new ArgumentOutOfRangeException(nameof(origin)),
        };
        _position = Math.Clamp(target, 0, Length);
        return _position;
    }

    public override void Flush()
    {
    }

    public override void SetLength(long value) => throw new NotSupportedException();

    public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
}
