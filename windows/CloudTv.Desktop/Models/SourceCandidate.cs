using System.Globalization;
using System.Text.Json.Serialization;
using Microsoft.UI.Xaml.Media;
using Windows.UI;

namespace CloudTv.Desktop.Models;

public sealed class SourceCandidate
{
    public required string Id { get; init; }
    public required string ProviderId { get; init; }
    public required string ProviderName { get; init; }
    public required string ProviderGlyph { get; init; }
    public required string ProviderColor { get; init; }
    public required string FileName { get; init; }
    public required List<string> Tags { get; init; }
    public required string SizeText { get; init; }
    public required string Audio { get; init; }
    public required string Subtitle { get; init; }
    public required int Score { get; init; }
    public int? Seeders { get; init; }

    [JsonIgnore] public bool IsCloud => ProviderId != "magnet";
    [JsonIgnore] public string DetailLine => $"{SizeText}  ·  {Audio}  ·  {Subtitle}";
    [JsonIgnore] public string MetricText =>
        Seeders is { } seeders
            ? string.Create(CultureInfo.InvariantCulture, $"{seeders} 做种")
            : string.Create(CultureInfo.InvariantCulture, $"画质 {Score}");

    [JsonIgnore] public Brush ProviderBrush
    {
        get
        {
            var hex = ProviderColor.TrimStart('#');
            var color = Color.FromArgb(
                255,
                Convert.ToByte(hex[..2], 16),
                Convert.ToByte(hex.Substring(2, 2), 16),
                Convert.ToByte(hex.Substring(4, 2), 16));
            return new SolidColorBrush(color);
        }
    }
}
