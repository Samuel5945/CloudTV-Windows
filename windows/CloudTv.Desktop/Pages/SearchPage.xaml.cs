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
    }

    private void SearchBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        ClearButton.Visibility = string.IsNullOrEmpty(SearchBox.Text) ? Visibility.Collapsed : Visibility.Visible;
        ApplyFilter();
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
        }
    }

    private void Reset_Click(object sender, RoutedEventArgs e)
    {
        _kind = "all";
        SearchBox.Text = string.Empty;
        UpdateFilterVisuals();
        ApplyFilter();
    }

    private void ApplyFilter()
    {
        var query = SearchBox.Text ?? string.Empty;
        var results = App.Catalog.Search(query, _kind == "all" ? null : _kind);
        ResultsRepeater.ItemsSource = results;
        ResultsPanel.Visibility = results.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        EmptyPanel.Visibility = results.Count > 0 ? Visibility.Collapsed : Visibility.Visible;
        ResultSummary.Text = $"共 {results.Count} 部作品";

        var trimmed = query.Trim();
        if (trimmed.Length > 0)
        {
            ResultTitle.Text = $"“{trimmed}” 的搜索结果";
            EmptyHint.Text = $"没有找到和“{trimmed}”匹配的作品，换个关键词或清空条件试试。";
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
}
