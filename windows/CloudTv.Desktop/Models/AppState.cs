namespace CloudTv.Desktop.Models;

public sealed class AppSettings
{
    public bool HardwareDecoding { get; set; } = true;
    public bool AutoAlignSubtitles { get; set; } = true;
    public bool AutoPlay { get; set; } = true;
}

public sealed class HistoryRecord
{
    public string MediaId { get; set; } = string.Empty;
    public string SourceId { get; set; } = string.Empty;
    public DateTimeOffset WatchedAt { get; set; }
}

public sealed class AppState
{
    public List<string> Favorites { get; set; } = [];
    public List<HistoryRecord> History { get; set; } = [];
    public AppSettings Settings { get; set; } = new();
}
