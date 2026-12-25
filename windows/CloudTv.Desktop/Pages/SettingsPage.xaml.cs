using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;

namespace CloudTv.Desktop.Pages;

public sealed partial class SettingsPage : Page
{
    private bool _loading;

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
}
