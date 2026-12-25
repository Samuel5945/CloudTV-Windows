using System.Text.Encodings.Web;
using System.Text.Json;
using CloudTv.Desktop.Models;

namespace CloudTv.Desktop.Services;

public sealed class LocalStore
{
    private static readonly JsonSerializerOptions JsonOptions = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    private readonly string _file;

    public LocalStore(string directory)
    {
        Directory.CreateDirectory(directory);
        _file = Path.Combine(directory, "state.json");
        Load();
    }

    public AppState State { get; private set; } = new();
    public event Action? Changed;

    public bool IsFavorite(string id) => State.Favorites.Contains(id, StringComparer.OrdinalIgnoreCase);

    public bool ToggleFavorite(string id)
    {
        if (!State.Favorites.Remove(id))
        {
            State.Favorites.Insert(0, id);
        }

        Save();
        return State.Favorites.Contains(id, StringComparer.OrdinalIgnoreCase);
    }

    public void RecordPlayback(string mediaId, string sourceId)
    {
        State.History.RemoveAll(record => record.MediaId.Equals(mediaId, StringComparison.OrdinalIgnoreCase));
        State.History.Insert(0, new HistoryRecord
        {
            MediaId = mediaId,
            SourceId = sourceId,
            WatchedAt = DateTimeOffset.Now,
        });
        if (State.History.Count > 30)
        {
            State.History.RemoveRange(30, State.History.Count - 30);
        }

        Save();
    }

    public void ClearHistory()
    {
        State.History.Clear();
        Save();
    }

    public void Save()
    {
        try
        {
            var temp = _file + ".tmp";
            File.WriteAllText(temp, JsonSerializer.Serialize(State, JsonOptions));
            File.Move(temp, _file, true);
        }
        catch
        {
            // A prototype must not crash on a locked or read-only profile folder.
        }

        Changed?.Invoke();
    }

    private void Load()
    {
        try
        {
            if (File.Exists(_file))
            {
                State = JsonSerializer.Deserialize<AppState>(File.ReadAllText(_file), JsonOptions) ?? new AppState();
            }
        }
        catch
        {
            State = new AppState();
        }

        State.Favorites ??= [];
        State.History ??= [];
        State.Settings ??= new AppSettings();
    }
}
