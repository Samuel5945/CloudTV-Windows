using System.Globalization;
using System.Text.Json.Serialization;
using CloudTv.Desktop.Services;
using Microsoft.UI.Xaml.Media;

namespace CloudTv.Desktop.Models;

public sealed class MediaItem
{
    public string Id { get; set; } = string.Empty;
    public string ImdbId { get; set; } = string.Empty;
    public string Title { get; set; } = string.Empty;
    public string OriginalTitle { get; set; } = string.Empty;
    public int Year { get; set; }
    public string Kind { get; set; } = "movie";
    public double Rating { get; set; }
    public string Runtime { get; set; } = string.Empty;
    public List<string> Genres { get; set; } = [];
    public string Overview { get; set; } = string.Empty;
    public List<string> Cast { get; set; } = [];
    public string Accent { get; set; } = "#7DCCFF";
    public bool Featured { get; set; }
    public string Highlight { get; set; } = string.Empty;

    [JsonIgnore] public bool IsSeries => Kind == "series";
    [JsonIgnore] public string KindLabel => IsSeries ? "剧集" : "电影";
    [JsonIgnore] public string RatingText => Rating.ToString("0.0", CultureInfo.InvariantCulture);
    [JsonIgnore] public string GenreLine => string.Join(" / ", Genres);
    [JsonIgnore] public string CardMeta => $"{Year} · {GenreLine}";
    [JsonIgnore] public string MetaLine => $"{Year} · {KindLabel} · {Runtime} · {GenreLine}";
    [JsonIgnore] public string CastLine => string.Join(" / ", Cast);
    [JsonIgnore] public string SearchText =>
        $"{Title} {OriginalTitle} {KindLabel} {GenreLine} {string.Join(' ', Cast)}";

    [JsonIgnore] public ImageSource PosterImage => AssetUris.Image($"Assets/Media/{ImdbId}-poster.jpg");
    [JsonIgnore] public ImageSource BackdropImage => AssetUris.Image($"Assets/Media/{ImdbId}-backdrop.jpg");
}
