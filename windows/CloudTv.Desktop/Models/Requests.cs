namespace CloudTv.Desktop.Models;

public sealed record PlaybackRequest(string MediaId, string SourceId);

public sealed record SearchRequest(string? Query = null, string? Kind = null);
