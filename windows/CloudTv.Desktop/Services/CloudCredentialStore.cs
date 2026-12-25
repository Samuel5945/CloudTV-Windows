using System.Text.Json;

namespace CloudTv.Desktop.Services;

public sealed class CloudSession
{
    public string Cookie { get; set; } = string.Empty;
    public string SavedAt { get; set; } = string.Empty;
}

/// <summary>
/// Local store for cloud-drive session cookies captured from the in-app
/// WebView2 login window. It deliberately stays in the app's local data root
/// and is never sent anywhere except the matching provider's own API hosts.
/// </summary>
public static class CloudCredentialStore
{
    private static readonly JsonSerializerOptions JsonOptions = new() { WriteIndented = true };

    private static string FilePath => Path.Combine(App.StorageRoot, "cloud-session.json");

    public static CloudSession? Get(string provider)
    {
        var sessions = Load();
        return sessions.TryGetValue(provider, out var session) && !string.IsNullOrWhiteSpace(session.Cookie)
            ? session
            : null;
    }

    public static void Save(string provider, string cookie)
    {
        var sessions = Load();
        sessions[provider] = new CloudSession
        {
            Cookie = cookie,
            SavedAt = DateTimeOffset.Now.ToString("O"),
        };
        Persist(sessions);
        App.Log($"Cloud session saved for {provider} ({cookie.Length} chars)");
    }

    public static void Clear(string provider)
    {
        var sessions = Load();
        if (sessions.Remove(provider))
        {
            Persist(sessions);
            App.Log($"Cloud session cleared for {provider}");
        }
    }

    private static Dictionary<string, CloudSession> Load()
    {
        try
        {
            if (File.Exists(FilePath))
            {
                var json = File.ReadAllText(FilePath);
                return JsonSerializer.Deserialize<Dictionary<string, CloudSession>>(json) ??
                       new Dictionary<string, CloudSession>(StringComparer.OrdinalIgnoreCase);
            }
        }
        catch (Exception ex)
        {
            App.Log("Cloud session load failed: " + ex.Message);
        }

        return new Dictionary<string, CloudSession>(StringComparer.OrdinalIgnoreCase);
    }

    private static void Persist(Dictionary<string, CloudSession> sessions)
    {
        Directory.CreateDirectory(App.StorageRoot);
        File.WriteAllText(FilePath, JsonSerializer.Serialize(sessions, JsonOptions));
    }
}
