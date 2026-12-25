using System.Globalization;
using System.Text.Json.Serialization;
using Microsoft.UI.Xaml.Media;

namespace CloudTv.Desktop.Models;

public sealed class HistoryEntry
{
    public required MediaItem Media { get; init; }
    public required SourceCandidate Source { get; init; }
    public required DateTimeOffset WatchedAt { get; init; }

    [JsonIgnore] public string TimeLabel => FormatTime(WatchedAt);
    [JsonIgnore] public string MetaLine => $"{Media.KindLabel} · {Media.Year} · {Source.ProviderName} · {Source.MetricText}";
    [JsonIgnore] public string SubLine => $"{Media.OriginalTitle} · {Source.SizeText} · {Source.Audio}";
    [JsonIgnore] public ImageSource Thumb => Media.PosterImage;

    private static string FormatTime(DateTimeOffset when)
    {
        var now = DateTimeOffset.Now;
        var local = when.ToLocalTime();
        if (now - when < TimeSpan.FromMinutes(1)) return "刚刚";
        if (now - when < TimeSpan.FromMinutes(60)) return $"{(int)(now - when).TotalMinutes} 分钟前";
        if (local.Date == now.Date) return "今天 " + local.ToString("HH:mm", CultureInfo.InvariantCulture);
        if (local.Date == now.Date.AddDays(-1)) return "昨天 " + local.ToString("HH:mm", CultureInfo.InvariantCulture);
        return local.ToString("yyyy/M/d", CultureInfo.InvariantCulture);
    }
}
