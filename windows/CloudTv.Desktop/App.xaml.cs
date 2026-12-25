using CloudTv.Desktop.Services;
using Microsoft.UI.Xaml;

namespace CloudTv.Desktop;

public partial class App : Application
{
    public static MainWindow Shell { get; private set; } = null!;
    public static Catalog Catalog { get; private set; } = null!;
    public static LocalStore Store { get; private set; } = null!;
    public static OnlineCatalog Online { get; private set; } = null!;
    public static string StorageRoot { get; private set; } = null!;
    public static bool IsSmoke { get; private set; }
    public static string? SmokeOutput { get; private set; }
    private static CloudLoginWindow? _standaloneLoginWindow;

    public App()
    {
        Log("App ctor before InitializeComponent");
        InitializeComponent();
        Log("App ctor after InitializeComponent");
        UnhandledException += (_, e) =>
        {
            Log("UnhandledException: " + e.Exception);
        };
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        Log("OnLaunched enter");
        try
        {
            Launch();
            Log("OnLaunched completed");
        }
        catch (Exception ex)
        {
            Log("OnLaunched exception: " + ex);
            throw;
        }
    }

    private static void Launch()
    {
        var commandLine = Environment.GetCommandLineArgs();
        var smokeIndex = Array.IndexOf(commandLine, "--smoke");
        IsSmoke = smokeIndex >= 0;
        if (IsSmoke)
        {
            SmokeOutput = smokeIndex + 1 < commandLine.Length && !commandLine[smokeIndex + 1].StartsWith("--")
                ? commandLine[smokeIndex + 1]
                : Path.Combine(AppContext.BaseDirectory, "smoke-output");
        }

        var localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        var profileDirectory = IsSmoke
            ? Path.Combine(localAppData, "CloudTV", "smoke")
            : Path.Combine(localAppData, "CloudTV");
        var fallbackProfile = Path.Combine(AppContext.BaseDirectory, IsSmoke ? "smoke-profile" : "profile");
        if (IsSmoke)
        {
            ResetSmokeProfile(profileDirectory);
            ResetSmokeProfile(fallbackProfile);
        }

        Catalog = Catalog.Load();
        string storageRoot;
        try
        {
            Directory.CreateDirectory(profileDirectory);
            var probe = Path.Combine(profileDirectory, ".write-probe-" + Environment.ProcessId);
            File.WriteAllText(probe, "ok");
            File.Delete(probe);
            storageRoot = profileDirectory;
        }
        catch (Exception ex) when (ex is UnauthorizedAccessException or IOException)
        {
            Log("Profile directory unavailable, using a local fallback: " + ex.Message);
            Directory.CreateDirectory(fallbackProfile);
            storageRoot = fallbackProfile;
        }

        StorageRoot = storageRoot;
        Store = new LocalStore(storageRoot);
        Online = new OnlineCatalog(Catalog, Path.Combine(storageRoot, "online-cache.json"));
        Log("Catalog and store loaded");

        var cloudLoginIndex = Array.IndexOf(commandLine, "--cloud-login");
        if (cloudLoginIndex >= 0 && cloudLoginIndex + 1 < commandLine.Length)
        {
            _standaloneLoginWindow = new CloudLoginWindow(commandLine[cloudLoginIndex + 1]);
            _standaloneLoginWindow.Activate();
            return;
        }

        var torrentTestIndex = Array.IndexOf(commandLine, "--torrent-test");
        if (torrentTestIndex >= 0 && torrentTestIndex + 2 < commandLine.Length)
        {
            var magnet = commandLine[torrentTestIndex + 1];
            var logPath = commandLine[torrentTestIndex + 2];
            Shell = new MainWindow();
            Shell.Activate();
            Shell.Navigate("home");
            _ = Task.Run(async () =>
            {
                await Task.Delay(2500);
                await TorrentDiagnostics.RunAsync(magnet, logPath);
            });
            return;
        }

        Shell = new MainWindow();
        Shell.Closed += (_, _) =>
        {
            try { TorrentStreamService.Shared.DisposeAsync().AsTask().Wait(1500); } catch { }
        };
        Log("MainWindow constructed");
        Shell.Activate();
        Log("Window activated");
        Shell.Navigate("home");
        Log("Navigated home");

        if (IsSmoke && SmokeOutput is not null)
        {
            _ = RunSmokeAsync();
        }
    }

    private static void ResetSmokeProfile(string directory)
    {
        try
        {
            if (!Directory.Exists(directory))
            {
                return;
            }

            foreach (var file in new[] { "state.json", "state.json.tmp", "online-cache.json", "online-cache.json.tmp" })
            {
                var path = Path.Combine(directory, file);
                if (File.Exists(path))
                {
                    File.Delete(path);
                }
            }

            foreach (var folder in new[] { "torrents", ".engine" })
            {
                var path = Path.Combine(directory, folder);
                if (Directory.Exists(path))
                {
                    Directory.Delete(path, recursive: true);
                }
            }
        }
        catch
        {
            // A stale smoke profile is harmless; the new run overwrites it.
        }
    }

    private static async Task RunSmokeAsync()
    {
        try
        {
            await SmokeRunner.RunAsync(Shell, SmokeOutput!);
            Environment.Exit(0);
        }
        catch (Exception ex)
        {
            Log("Smoke failed: " + ex);
            try
            {
                Directory.CreateDirectory(SmokeOutput!);
                File.WriteAllText(Path.Combine(SmokeOutput!, "smoke-error.txt"), ex.ToString());
            }
            catch
            {
                // already logged
            }

            Environment.Exit(1);
        }
    }

    public static void Log(string message)
    {
        try
        {
            File.AppendAllText(
                Path.Combine(AppContext.BaseDirectory, "startup.log"),
                $"[{DateTime.Now:HH:mm:ss.fff}] {message}{Environment.NewLine}");
        }
        catch
        {
            // Diagnostics must never be the reason the app fails.
        }
    }
}
