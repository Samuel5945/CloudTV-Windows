using CloudTv.Desktop.Services;
using Microsoft.UI.Xaml;

namespace CloudTv.Desktop;

public partial class App : Application
{
    public static MainWindow Shell { get; private set; } = null!;
    public static Catalog Catalog { get; private set; } = null!;
    public static LocalStore Store { get; private set; } = null!;
    public static bool IsSmoke { get; private set; }
    public static string? SmokeOutput { get; private set; }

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
            try { File.Delete(Path.Combine(profileDirectory, "state.json")); } catch { /* first run */ }
            try
            {
                if (Directory.Exists(fallbackProfile))
                {
                    Directory.Delete(fallbackProfile, recursive: true);
                }
            }
            catch
            {
                // A stale smoke profile is harmless; the new run overwrites it.
            }
        }

        Catalog = Catalog.Load();
        try
        {
            Store = new LocalStore(profileDirectory);
        }
        catch (Exception ex) when (ex is UnauthorizedAccessException or IOException)
        {
            Log("Profile directory unavailable, using a local fallback: " + ex.Message);
            Store = new LocalStore(fallbackProfile);
        }

        Log("Catalog and store loaded");

        Shell = new MainWindow();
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
