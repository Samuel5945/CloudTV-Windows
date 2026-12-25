using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using CloudTv.Desktop.Services;

namespace CloudTv.Desktop.Pages;

public sealed partial class SettingsPage : Page
{
    private bool _loading;
    private CloudLoginWindow? _loginWindow;

    public SettingsPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        _loading = true;
        var settings = App.Store.State.Settings;
        HardwareSwitch.IsOn = settings.HardwareDecoding;
        AutoAlignSwitch.IsOn = settings.AutoAlignSubtitles;
        AutoPlaySwitch.IsOn = settings.AutoPlay;
        TorrentioSwitch.IsOn = settings.EnableTorrentio;
        KnabenSwitch.IsOn = settings.EnableKnaben;
        AliyunShareSwitch.IsOn = settings.SearchAliyunShares;
        QuarkShareSwitch.IsOn = settings.SearchQuarkShares;
        BaiduShareSwitch.IsOn = settings.SearchBaiduShares;
        _loading = false;
        SavedText.Text = "偏好会自动保存在本机。";
        UpdateCloudLoginUi();
    }

    private void Setting_Toggled(object sender, RoutedEventArgs e)
    {
        if (_loading || sender is not ToggleSwitch { Tag: string key } toggle)
        {
            return;
        }

        var settings = App.Store.State.Settings;
        switch (key)
        {
            case "hardware":
                settings.HardwareDecoding = toggle.IsOn;
                break;
            case "autoalign":
                settings.AutoAlignSubtitles = toggle.IsOn;
                break;
            case "autoplay":
                settings.AutoPlay = toggle.IsOn;
                break;
            case "torrentio":
                settings.EnableTorrentio = toggle.IsOn;
                break;
            case "knaben":
                settings.EnableKnaben = toggle.IsOn;
                break;
            case "aliyunshare":
                settings.SearchAliyunShares = toggle.IsOn;
                break;
            case "quarkshare":
                settings.SearchQuarkShares = toggle.IsOn;
                break;
            case "baidushare":
                settings.SearchBaiduShares = toggle.IsOn;
                break;
        }

        App.Store.Save();
        SavedText.Text = $"已保存 · {DateTime.Now:HH:mm:ss}";
    }

    internal void ScrollForSmoke(double offset)
    {
        SettingsScroll.ChangeView(null, offset, null, true);
    }

    internal void ToggleHardwareForSmoke() => HardwareSwitch.IsOn = !HardwareSwitch.IsOn;

    internal bool HardwareDecodingForSmoke => App.Store.State.Settings.HardwareDecoding;

    internal void ToggleKnabenForSmoke() => KnabenSwitch.IsOn = !KnabenSwitch.IsOn;

    internal bool KnabenEnabledForSmoke => App.Store.State.Settings.EnableKnaben;

    internal void ToggleQuarkShareForSmoke() => QuarkShareSwitch.IsOn = !QuarkShareSwitch.IsOn;

    internal bool QuarkShareEnabledForSmoke => App.Store.State.Settings.SearchQuarkShares;

    private void UpdateCloudLoginUi()
    {
        var hasQuark = CloudCredentialStore.Get("quark") is not null;
        QuarkSessionText.Text = hasQuark ? "已保存会话" : "未连接";
        QuarkLoginButton.Content = hasQuark ? "重新登录" : "扫码登录";
        QuarkLogoutButton.Visibility = hasQuark ? Visibility.Visible : Visibility.Collapsed;

        var hasBaidu = CloudCredentialStore.Get("baidu") is not null;
        BaiduSessionText.Text = hasBaidu ? "已保存会话" : "未连接";
        BaiduLoginButton.Content = hasBaidu ? "重新登录" : "扫码登录";
        BaiduLogoutButton.Visibility = hasBaidu ? Visibility.Visible : Visibility.Collapsed;
    }

    private void ShowCloudLogin(string provider)
    {
        if (_loginWindow is not null)
        {
            _loginWindow.Activate();
            return;
        }

        var window = new CloudLoginWindow(provider);
        _loginWindow = window;
        window.Closed += (_, _) =>
        {
            _loginWindow = null;
            UpdateCloudLoginUi();
        };
        window.Activate();
    }

    private void QuarkLogin_Click(object sender, RoutedEventArgs e) => ShowCloudLogin("quark");

    private void BaiduLogin_Click(object sender, RoutedEventArgs e) => ShowCloudLogin("baidu");

    private void QuarkLogout_Click(object sender, RoutedEventArgs e)
    {
        CloudCredentialStore.Clear("quark");
        UpdateCloudLoginUi();
    }

    private void BaiduLogout_Click(object sender, RoutedEventArgs e)
    {
        CloudCredentialStore.Clear("baidu");
        UpdateCloudLoginUi();
    }
}
