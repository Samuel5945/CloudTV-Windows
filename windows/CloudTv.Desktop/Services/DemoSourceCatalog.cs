using System.Globalization;
using CloudTv.Desktop.Models;

namespace CloudTv.Desktop.Services;

/// <summary>
/// Curated source rows for the prototype's detail page. They deliberately look like
/// real CloudTV candidates but are generated from bundled templates, not from a live
/// search. Selecting any row plays the bundled trailer.
/// </summary>
public static class DemoSourceCatalog
{
    private static readonly Dictionary<string, IReadOnlyList<SourceCandidate>> Cache = new();

    public static IReadOnlyList<SourceCandidate> For(MediaItem item)
    {
        lock (Cache)
        {
            if (Cache.TryGetValue(item.Id, out var cached))
            {
                return cached;
            }
        }

        var built = Build(item);
        lock (Cache)
        {
            Cache[item.Id] = built;
        }

        return built;
    }

    public static SourceCandidate? Find(MediaItem item, string? sourceId) =>
        For(item).FirstOrDefault(source => source.Id == sourceId);

    public static List<SourceCandidate> Sorted(MediaItem item, bool bySeeders)
    {
        var sources = For(item);
        return bySeeders
            ? sources.OrderByDescending(source => source.Seeders ?? -1)
                .ThenByDescending(source => source.Score)
                .ToList()
            : sources.OrderByDescending(source => source.Score).ToList();
    }

    private static List<SourceCandidate> Build(MediaItem item)
    {
        var seed = StableHash(item.Id);
        var stamp = item.OriginalTitle.Replace(":", string.Empty).Replace("'", string.Empty).Replace(" ", ".");
        var block = item.IsSeries
            ? $"{stamp}.S01E01"
            : $"{stamp}.{item.Year.ToString(CultureInfo.InvariantCulture)}";
        var zhBlock = item.IsSeries
            ? $"{item.Title}.S01E01"
            : $"{item.Title}.{item.Year.ToString(CultureInfo.InvariantCulture)}";

        var magnet4kSeeders = 120 + seed % 180;
        var magnet1080Seeders = 180 + seed % 520;

        return
        [
            new SourceCandidate
            {
                Id = "aliyun-4k",
                ProviderId = "aliyun",
                ProviderName = "阿里云盘",
                ProviderGlyph = "阿",
                ProviderColor = "#2F62FF",
                FileName = $"{block}.2160p.UHD.BluRay.x265.10bit.HDR.DTS-HD.MA.5.1-SWTYBLZ.mkv",
                Tags = ["4K", "HDR10", "蓝光原盘", "HEVC"],
                SizeText = Gb(18m + seed % 79 / 10m),
                Audio = "DTS-HD MA 5.1",
                Subtitle = "简中 / 繁中",
                Score = 95 + seed % 3,
            },
            new SourceCandidate
            {
                Id = "aliyun-1080p",
                ProviderId = "aliyun",
                ProviderName = "阿里云盘",
                ProviderGlyph = "阿",
                ProviderColor = "#2F62FF",
                FileName = $"{block}.1080p.BluRay.x264.DTS-HD.MA.5.1-FRDS.mkv",
                Tags = ["1080P", "蓝光原盘", "高码率"],
                SizeText = Gb(7m + seed % 49 / 10m),
                Audio = "DTS-HD MA 5.1",
                Subtitle = "简中",
                Score = 83 + seed % 2,
            },
            new SourceCandidate
            {
                Id = "quark-4k",
                ProviderId = "quark",
                ProviderName = "夸克网盘",
                ProviderGlyph = "夸",
                ProviderColor = "#0E9F8A",
                FileName = $"{block}.2160p.WEB-DL.H265.HDR.DDP5.1-ADWeb.mp4",
                Tags = ["4K", "HDR", "WEB-DL", "HEVC"],
                SizeText = Gb(8m + seed % 59 / 10m),
                Audio = "DDP 5.1",
                Subtitle = "简中 / 中英",
                Score = 88 + seed % 2,
            },
            new SourceCandidate
            {
                Id = "quark-1080p",
                ProviderId = "quark",
                ProviderName = "夸克网盘",
                ProviderGlyph = "夸",
                ProviderColor = "#0E9F8A",
                FileName = $"{zhBlock}.1080p.中英双字.mp4",
                Tags = ["1080P", "中英双字", "小体积"],
                SizeText = Gb(2.2m + seed % 22 / 10m),
                Audio = "AAC 2.0",
                Subtitle = "中英双字",
                Score = 74 + seed % 2,
            },
            new SourceCandidate
            {
                Id = "magnet-4k",
                ProviderId = "magnet",
                ProviderName = "免费磁力",
                ProviderGlyph = "磁",
                ProviderColor = "#D9772E",
                FileName = $"{block}.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.Atmos.7.1-FGT.mkv",
                Tags = ["4K", "杜比视界", "REMUX", "Atmos"],
                SizeText = Gb(46m + seed % 239 / 10m),
                Audio = "TrueHD 7.1 Atmos",
                Subtitle = "简中 / 繁中",
                Score = 98 + seed % 2,
                Seeders = magnet4kSeeders,
            },
            new SourceCandidate
            {
                Id = "magnet-1080p",
                ProviderId = "magnet",
                ProviderName = "免费磁力",
                ProviderGlyph = "磁",
                ProviderColor = "#D9772E",
                FileName = $"{block}.1080p.BluRay.x264.DTS-WiKi.mkv",
                Tags = ["1080P", "蓝光原盘", "DTS"],
                SizeText = Gb(8m + seed % 69 / 10m),
                Audio = "DTS 5.1",
                Subtitle = "简中",
                Score = 82 + seed % 2,
                Seeders = magnet1080Seeders,
            },
        ];
    }

    private static string Gb(decimal value) =>
        value.ToString("0.0", CultureInfo.InvariantCulture) + " GB";

    private static int StableHash(string text)
    {
        unchecked
        {
            uint hash = 2166136261;
            foreach (var ch in text)
            {
                hash ^= ch;
                hash *= 16777619;
            }

            return (int)(hash & 0x7FFFFFFF);
        }
    }
}
