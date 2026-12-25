using Microsoft.UI.Xaml;
using Microsoft.Web.WebView2.Core;
using CloudTv.Desktop.Services;
using Windows.Graphics;

namespace CloudTv.Desktop;

public sealed partial class CloudLoginWindow : Window
{
    private readonly string _provider;
    private bool _webViewReady;

    public CloudLoginWindow(string provider)
    {
        InitializeComponent();
        _provider = provider;
        var isQuark = provider == "quark";
        Title = isQuark ? "CloudTV · 连接夸克网盘" : "CloudTV · 连接百度网盘";
        HeadingText.Text = isQuark ? "连接夸克网盘" : "连接百度网盘";
        InstructionsText.Text = isQuark
            ? "请在下面的网页中使用夸克 App 扫码登录。登录成功后回到这里点「我已登录，保存会话」。会话 cookie 只保存在本机，用于后续的网盘转存与播放。"
            : "请在下面的网页中使用百度网盘 App 扫码登录。登录成功后回到这里点「我已登录，保存会话」。会话 cookie 只保存在本机，用于后续的网盘转存与播放。";
        try
        {
            AppWindow.Resize(new SizeInt32(1500, 1000));
        }
        catch
        {
            // The default window size still works.
        }
    }

    private async void Browser_Loaded(object sender, RoutedEventArgs e)
    {
        if (_webViewReady)
        {
            return;
        }

        _webViewReady = true;
        try
        {
            StatusText.Text = "正在启动内嵌浏览器…";
            var dataFolder = Path.Combine(App.StorageRoot, "webview2");
            Microsoft.Web.WebView2.Core.CoreWebView2Environment environment;
            try
            {
                Directory.CreateDirectory(dataFolder);
                environment = await Microsoft.Web.WebView2.Core.CoreWebView2Environment.CreateWithOptionsAsync(
                    null, dataFolder, null);
            }
            catch (Exception ex) when (ex is UnauthorizedAccessException or IOException)
            {
                dataFolder = Path.Combine(AppContext.BaseDirectory, "webview2-data");
                Directory.CreateDirectory(dataFolder);
                environment = await Microsoft.Web.WebView2.Core.CoreWebView2Environment.CreateWithOptionsAsync(
                    null, dataFolder, null);
            }
            await Browser.EnsureCoreWebView2Async(environment);
            Browser.CoreWebView2.Navigate(_provider == "quark" ? "https://pan.quark.cn/" : "https://pan.baidu.com/disk/main");
            StatusText.Text = "请在上面的网页里完成登录（可扫码），然后点「我已登录，保存会话」。";
            Browser.CoreWebView2.NavigationCompleted += async (_, args) =>
            {
                if (args.IsSuccess)
                {
                    await Browser.CoreWebView2.ExecuteScriptAsync("document.body.style.zoom='0.6';");
                    StatusText.Text = "请在上面的网页里完成登录（可扫码），然后点「我已登录，保存会话」。";
                }
                else if (args.WebErrorStatus != CoreWebView2WebErrorStatus.OperationCanceled)
                {
                    StatusText.Text = "登录网页加载失败：" + args.WebErrorStatus;
                }
            };
        }
        catch (Exception ex)
        {
            StatusText.Text = "无法启动内嵌浏览器：" + ex.Message;
        }
    }

    private async void Save_Click(object sender, RoutedEventArgs e)
    {
        if (!_webViewReady)
        {
            StatusText.Text = "登录网页还没加载好，请稍等一会儿。";
            return;
        }

        SaveButton.IsEnabled = false;
        StatusText.Text = "正在读取登录会话…";
        try
        {
            var cookie = await CollectCookiesAsync();
            if (string.IsNullOrWhiteSpace(cookie))
            {
                StatusText.Text = "没有发现登录 cookie。请先在网页里登录，再点保存。";
                return;
            }

            CloudCredentialStore.Save(_provider, cookie);
            StatusText.Text = "登录会话已保存到本机。可以关闭这个窗口了。";
            await Task.Delay(500);
            Close();
        }
        catch (Exception ex)
        {
            StatusText.Text = "保存登录会话失败：" + ex.Message;
        }
        finally
        {
            SaveButton.IsEnabled = true;
        }
    }

    private async Task<string> CollectCookiesAsync()
    {
        var urls = _provider == "quark"
            ? new[] { "https://pan.quark.cn/", "https://drive.quark.cn/", "https://drive-pc.quark.cn/" }
            : new[] { "https://pan.baidu.com/" };
        var parts = new List<string>();
        var seen = new HashSet<string>(StringComparer.Ordinal);
        foreach (var url in urls)
        {
            var cookies = await Browser.CoreWebView2.CookieManager.GetCookiesAsync(url);
            for (var index = 0; index < cookies.Count; index++)
            {
                var cookie = cookies[index];
                if (string.IsNullOrEmpty(cookie.Name))
                {
                    continue;
                }

                var pair = cookie.Name + "=" + cookie.Value;
                if (seen.Add(pair))
                {
                    parts.Add(pair);
                }
            }
        }

        return string.Join("; ", parts);
    }

    private void Cancel_Click(object sender, RoutedEventArgs e) => Close();
}
