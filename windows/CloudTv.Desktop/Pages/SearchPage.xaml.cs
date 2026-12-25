using CloudTv.Desktop.Models;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using Windows.UI;

namespace CloudTv.Desktop.Pages;

public sealed partial class SearchPage : Page
{
    private string _kind = "all";
    private CancellationTokenSource? _onlineCts;
    private IReadOnlyList<MediaItem> _onlineItems = [];
    private int _localCount;
    private bool _onlineLoading;
    private string? _onlineError;
    private int _onlineGeneration;

    public SearchPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        if (e.Parameter is SearchRequest request)
        {
            if (request.Kind is "movie" or "series")
            {
                _kind = request.Kind;
            }

            if (!string.IsNullOrWhiteSpace(request.Query))
            {
                SearchBox.Text = request.Query;
            }
        }

        UpdateFilterVisuals();
        ApplyFilter();
        ScheduleOnlineSearch();
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        base.OnNavigatedFrom(e);
        _onlineGeneration++;
        _onlineCts?.Cancel();
        _onlineCts?.Dispose();
        _onlineCts = null;
    }

    private void SearchBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        ClearButton.Visibility = string.IsNullOrEmpty(SearchBox.Text) ? Visibility.Collapsed : Visibility.Visible;
        ApplyFilter();
        ScheduleOnlineSearch();
    }

    private void ClearButton_Click(object sender, RoutedEventArgs e)
    {
        SearchBox.Text = string.Empty;
        SearchBox.Focus(FocusState.Programmatic);
    }

    private void QuickSearch_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: string query })
        {
            SearchBox.Text = query;
            SearchBox.SelectionStart = SearchBox.Text.Length;
        }
    }

    private void Filter_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: string kind })
        {
            _kind = kind;
            UpdateFilterVisuals();
            ApplyFilter();
            ScheduleOnlineSearch();
        }
    }

    private void Reset_Click(object sender, RoutedEventArgs e)
    {
        _kind = "all";
        SearchBox.Text = string.Empty;
        UpdateFilterVisuals();
        ApplyFilter();
        ScheduleOnlineSearch();
    }

    private void ApplyFilter()
    {
        var query = SearchBox.Text ?? string.Empty;
        var results = App.Catalog.Search(query, _kind == "all" ? null : _kind);
        _localCount = results.Count;
        ResultsRepeater.ItemsSource = results;
        ResultsPanel.Visibility = results.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        ResultSummary.Text = $"本地片单 · {results.Count} 部";

        var trimmed = query.Trim();
        if (trimmed.Length > 0)
        {
            ResultTitle.Text = $"“{trimmed}” 的搜索结果";
            EmptyHint.Text = $"没有找到和“{trimmed}”匹配的本地作品，看看下面的在线结果，或换个关键词。";
        }
        else
        {
            ResultTitle.Text = _kind switch
            {
                "movie" => "全部电影",
                "series" => "全部剧集",
                _ => "全部片单",
            };
            EmptyHint.Text = "换个关键词，或清空条件看看全部片单。";
        }

        UpdateEmptyState();
    }

    // ------------------------------------------------------------ online search

    private void ScheduleOnlineSearch()
    {
        _onlineGeneration++;
        _onlineCts?.Cancel();
        _onlineCts?.Dispose();
        _onlineCts = new CancellationTokenSource();
        var token = _onlineCts.Token;
        var query = (SearchBox.Text ?? string.Empty).Trim();

        if (query.Length == 0)
        {
            _onlineItems = [];
            _onlineLoading = false;
            _onlineError = null;
            UpdateOnlineUi();
            UpdateEmptyState();
            return;
        }

        _onlineItems = [];
        _onlineLoading = true;
        _onlineError = null;
        UpdateOnlineUi();
        UpdateEmptyState();

        var generation = _onlineGeneration;
        var kind = _kind == "all" ? null : _kind;
        _ = SearchOnlineAsync(query, kind, generation, token);
    }

    private async Task SearchOnlineAsync(string query, string? kind, int generation, CancellationToken token)
    {
        try
        {
            await Task.Delay(350, token);
            var results = await App.Online.SearchAsync(query, kind, token);
            if (generation != _onlineGeneration || token.IsCancellationRequested)
            {
                return;
            }

            var local = App.Catalog.Search(query, kind);
            var localIds = local.Select(item => item.Id).ToHashSet(StringComparer.OrdinalIgnoreCase);
            var deduped = new List<MediaItem>();
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var online in results)
            {
                var known = string.IsNullOrWhiteSpace(online.ImdbId)
                    ? null
                    : App.Catalog.FindByImdb(online.ImdbId);
                var item = known ?? online;
                if (localIds.Contains(item.Id) || !seen.Add(item.Id))
                {
                    continue;
                }

                deduped.Add(item);
            }

            _onlineItems = deduped;
            _onlineLoading = false;
            _onlineError = null;
        }
        catch (OperationCanceledException)
        {
            return;
        }
        catch (Exception ex)
        {
            if (generation != _onlineGeneration)
            {
                return;
            }

            _onlineItems = [];
            _onlineLoading = false;
            _onlineError = "在线搜索暂时不可用：" + ex.Message;
        }

        if (generation == _onlineGeneration)
        {
            UpdateOnlineUi();
            UpdateEmptyState();
        }
    }

    private void UpdateOnlineUi()
    {
        var hasQuery = !string.IsNullOrWhiteSpace(SearchBox.Text);
        OnlineSection.Visibility = hasQuery ? Visibility.Visible : Visibility.Collapsed;
        OnlineRepeater.ItemsSource = _onlineItems;
        OnlineLoading.Visibility = _onlineLoading ? Visibility.Visible : Visibility.Collapsed;
        OnlineStatusText.Text = "正在搜索在线片库…";
        OnlineErrorText.Visibility = _onlineError is null ? Visibility.Collapsed : Visibility.Visible;
        OnlineErrorText.Text = _onlineError ?? string.Empty;
        OnlineCountText.Text = _onlineLoading || _onlineError is not null
            ? string.Empty
            : $"在线结果 · {_onlineItems.Count} 部";
    }

    private void UpdateEmptyState()
    {
        var hasQuery = !string.IsNullOrWhiteSpace(SearchBox.Text);
        var waitingForOnline = hasQuery && _onlineLoading;
        var showEmpty = _localCount == 0 && !waitingForOnline && _onlineItems.Count == 0 && _onlineError is null;
        EmptyPanel.Visibility = showEmpty ? Visibility.Visible : Visibility.Collapsed;
    }

    private void UpdateFilterVisuals()
    {
        SetFilterState(FilterAll, _kind == "all");
        SetFilterState(FilterMovie, _kind == "movie");
        SetFilterState(FilterSeries, _kind == "series");
    }

    private static void SetFilterState(Button button, bool selected)
    {
        var accent = (Brush)Application.Current.Resources["AccentBrush"];
        var secondary = (Brush)Application.Current.Resources["TextSecondaryBrush"];
        var accentSoft = (Brush)Application.Current.Resources["AccentSoftBrush"];

        button.Background = selected ? accentSoft : new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
        button.Foreground = selected ? accent : secondary;
        button.BorderBrush = selected
            ? accent
            : new SolidColorBrush(Color.FromArgb(255, 38, 57, 84));
        button.FontWeight = selected
            ? Microsoft.UI.Text.FontWeights.SemiBold
            : Microsoft.UI.Text.FontWeights.Normal;
    }

    internal void SetQueryForSmoke(string query)
    {
        SearchBox.Text = query;
    }

    internal bool IsOnlineLoadingForSmoke => _onlineLoading;

    internal int OnlineResultCountForSmoke => _onlineItems.Count;

    internal IReadOnlyList<MediaItem> OnlineItemsForSmoke => _onlineItems;
}
