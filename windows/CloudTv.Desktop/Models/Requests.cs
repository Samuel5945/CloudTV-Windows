namespace CloudTv.Desktop.Models;

public sealed record SearchRequest(string? Query = null, string? Kind = null);

public sealed record PlaybackStartRequest(
    MediaItem Media,
    SourceCandidate Source,
    int Season = 0,
    int Episode = 0);
