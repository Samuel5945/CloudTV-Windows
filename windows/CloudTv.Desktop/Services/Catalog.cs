using System.Text.Json;
using CloudTv.Desktop.Models;

namespace CloudTv.Desktop.Services;

public sealed class Catalog
{
    private readonly Dictionary<string, MediaItem> _byId;

    private Catalog(List<MediaItem> items)
    {
        Items = items;
        _byId = items.ToDictionary(item => item.Id, StringComparer.OrdinalIgnoreCase);
        Movies = items.Where(item => item.Kind == "movie").ToList();
        Series = items.Where(item => item.Kind == "series").ToList();
        Featured = items.Where(item => item.Featured).ToList();
    }

    public IReadOnlyList<MediaItem> Items { get; }
    public IReadOnlyList<MediaItem> Movies { get; }
    public IReadOnlyList<MediaItem> Series { get; }
    public IReadOnlyList<MediaItem> Featured { get; }

    public static Catalog Load()
    {
        var path = Path.Combine(AppContext.BaseDirectory, "Assets", "Data", "catalog.json");
        var options = new JsonSerializerOptions
        {
            PropertyNameCaseInsensitive = true,
            ReadCommentHandling = JsonCommentHandling.Skip,
            AllowTrailingCommas = true,
        };
        var items = JsonSerializer.Deserialize<List<MediaItem>>(File.ReadAllText(path), options)
                    ?? throw new InvalidOperationException("catalog.json is empty");
        return new Catalog(items);
    }

    public MediaItem? Find(string? id) =>
        string.IsNullOrWhiteSpace(id) ? null : _byId.GetValueOrDefault(id);

    public IReadOnlyList<MediaItem> Search(string? query, string? kind = null)
    {
        IEnumerable<MediaItem> items = Items;
        if (kind is "movie" or "series")
        {
            items = items.Where(item => item.Kind == kind);
        }

        if (!string.IsNullOrWhiteSpace(query))
        {
            var tokens = query.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
            items = items.Where(item => tokens.All(token =>
                item.SearchText.Contains(token, StringComparison.OrdinalIgnoreCase)));
        }

        return items.ToList();
    }
}
