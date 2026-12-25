using CloudTv.Desktop.Models;
using CloudTv.Desktop.Services;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using Windows.UI;

namespace CloudTv.Desktop.Pages;

public sealed partial class DetailPage : Page
{
    private MediaItem? _item;
    private List<SourceCandidate> _allSources = [];
    private List<SourceCandidate> _sources = [];
    private CancellationTokenSource? _sourceCts;
    private DispatcherQueueTimer? _noticeTimer;
    private bool _settingSelectors;
    private bool _sourceLoading;
    private string? _sourceError;
    private int _sourceGeneration;

    public DetailPage()
    {
        InitializeComponent();
    }

    protected override async void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        var id = e.Parameter as string;
        _item = App.Catalog.Find(id);
        if (_item is null && !string.IsNullOrWhiteSpace(id))
        {
            try
            {
                _item = await App.Online.GetDetailsAsync(id);
            }
            catch
            {
                _item = null;
            }

            if (_item is not null)
            {
                App.Catalog.RegisterOnline(_item);
            }
        }

        if (_item is null)
        {
            App.Shell.Navigate("home");
            return;
        }

        BindItem(_item);
        SetupSelectors(_item);
        SortCombo.SelectedIndex = 0;
        await LoadSourcesAsync();
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        base.OnNavigatedFrom(e);
        _sourceGeneration++;
        _sourceCts?.Cancel();
        _sourceCts?.Dispose();
        _sourceCts = null;
        _noticeTimer?.Stop();
    }

    private void BindItem(MediaItem item)
    {
        BackdropImage.Source = item.BackdropImage;
        PosterImage.Source = item.PosterImage;
        TitleText.Text = item.Title;
        OriginalText.Text = item.OriginalTitle;
        MetaText.Text = item.MetaLine;
        KindText.Text = item.KindLabel;
        RatingText.Text = item.RatingText;
        OverviewText.Text = item.Overview;
        GenreRepeater.ItemsSource = item.Genres;

        if (item.Cast.Count > 0)
        {
            CreditLabel.Text = "主演";
            CastText.Text = item.CastLine;
            CreditRow.Visibility = Visibility.Visible;
        }
        else if (item.Directors.Count > 0)
        {
            CreditLabel.Text = "导演";
            CastText.Text = string.Join(" / ", item.Directors);
            CreditRow.Visibility = Visibility.Visible;
        }
        else
        {
            CreditRow.Visibility = Visibility.Collapsed;
        }

        HighlightText.Text = item.Highlight;
        HighlightChip.Visibility = string.IsNullOrWhiteSpace(item.Highlight) ? Visibility.Collapsed : Visibility.Visible;
        EpisodeBadge.Visibility = Visibility.Collapsed;

        UpdateFavoriteUi();
    }

    private void SetupSelectors(MediaItem item)
    {
        _settingSelectors = true;
        try
        {
            SeasonBox.Items.Clear();
            EpisodeBox.Items.Clear();
            if (item.IsSeries)
            {
                EpisodeSelector.Visibility = Visibility.Visible;
                var seasons = item.SeasonCount > 0 ? item.SeasonCount : 10;
                for (var i = 1; i <= seasons; i++)
                {
                    SeasonBox.Items.Add(new ComboBoxItem { Content = $"第 {i} 季" });
                }

                for (var i = 1; i <= 30; i++)
                {
                    EpisodeBox.Items.Add(new ComboBoxItem { Content = $"第 {i} 集" });
                }

                SeasonBox.SelectedIndex = 0;
                EpisodeBox.SelectedIndex = 0;
            }
            else
            {
                EpisodeSelector.Visibility = Visibility.Collapsed;
                SeasonBox.SelectedIndex = -1;
                EpisodeBox.SelectedIndex = -1;
            }
        }
        finally
        {
            _settingSelectors = false;
        }
    }

    private int CurrentSeason => _item?.IsSeries == true ? Math.Max(1, SeasonBox.SelectedIndex + 1) : 0;
    private int CurrentEpisode => _item?.IsSeries == true ? Math.Max(1, EpisodeBox.SelectedIndex + 1) : 0;

    private async void EpisodeBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_settingSelectors || _item is null || !_item.IsSeries || SeasonBox.SelectedIndex < 0 || EpisodeBox.SelectedIndex < 0)
        {
            return;
        }

        await LoadSourcesAsync();
    }

    private async Task LoadSourcesAsync()
    {
        if (_item is null)
        {
            return;
        }

        _sourceCts?.Cancel();
        _sourceCts?.Dispose();
        var cts = new CancellationTokenSource();
        _sourceCts = cts;
        var generation = ++_sourceGeneration;

        var season = CurrentSeason;
        var episode = CurrentEpisode;
        _sourceLoading = true;
        _sourceError = null;
        _allSources = [];
        _sources = [];
        SourceRepeater.ItemsSource = null;
        UpdateSourceArea();

        try
        {
            var results = await SourceSearchService.SearchAsync(_item, season, episode, App.Store.State.Settings, cts.Token);
            if (generation != _sourceGeneration)
            {
                return;
            }

            _allSources = results.ToList();
            _sourceLoading = false;
            ApplySort();
            UpdateSourceArea();
        }
        catch (OperationCanceledException)
        {
            if (generation == _sourceGeneration)
            {
                _sourceLoading = false;
                UpdateSourceArea();
            }
        }
        catch (Exception ex)
        {
            if (generation != _sourceGeneration)
            {
                return;
            }

            _sourceLoading = false;
            _sourceError = ex.Message;
            UpdateSourceArea();
        }
    }

    private void ApplySort()
    {
        var bySeeders = SortCombo.SelectedIndex == 0;
        _sources = bySeeders
            ? _allSources.OrderByDescending(source => source.Seeders ?? -1).ThenByDescending(source => source.Score).ToList()
            : _allSources.OrderByDescending(source => source.Score).ThenByDescending(source => source.Seeders ?? -1).ToList();
        SourceRepeater.ItemsSource = _sources;
    }

    private void UpdateSourceArea()
    {
        SourceLoadingPanel.Visibility = _sourceLoading ? Visibility.Visible : Visibility.Collapsed;
        SourceErrorText.Visibility = !_sourceLoading && _sourceError is not null ? Visibility.Visible : Visibility.Collapsed;
        SourceEmptyText.Visibility = !_sourceLoading && _sourceError is null && _sources.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        SourceRepeater.Visibility = !_sourceLoading && _sources.Count > 0 ? Visibility.Visible : Visibility.Collapsed;

        if (_sourceError is not null)
        {
            SourceErrorText.Text = _sourceError;
        }

        if (_sourceLoading)
        {
            SourceStatusText.Text = _item?.IsSeries == true
                ? $"正在搜索真实片源（S{CurrentSeason:00}E{CurrentEpisode:00}）…"
                : "正在搜索真实片源（Torrentio + Knaben）…";
            SourceSubtitle.Text = "真实磁力搜索 · 正在获取候选";
            SourceHint.Text = "搜索中…";
            return;
        }

        if (_sourceError is not null)
        {
            SourceSubtitle.Text = "片源搜索失败";
            SourceHint.Text = string.Empty;
            return;
        }

        if (_sources.Count == 0)
        {
            SourceSubtitle.Text = "真实磁力搜索 · 0 个候选";
            SourceHint.Text = "0 个候选";
            return;
        }

        SourceSubtitle.Text = SortCombo.SelectedIndex == 0
            ? $"真实磁力候选 · 共 {_sources.Count} 个 · 按做种数从高到低"
            : $"真实磁力候选 · 共 {_sources.Count} 个 · 按画质评分从高到低";
        SourceHint.Text = $"{_sources.Count} 个候选";
    }

    private void SortCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_item is null || _sourceLoading || _allSources.Count == 0)
        {
            return;
        }

        ApplySort();
        UpdateSourceArea();
    }

    private void Favorite_Click(object sender, RoutedEventArgs e)
    {
        if (_item is not null)
        {
            ToggleFavorite();
        }
    }

    private void ToggleFavorite()
    {
        if (_item is null)
        {
            return;
        }

        var nowFavorite = App.Store.ToggleFavorite(_item.Id);
        UpdateFavoriteUi();
        ShowNotice(
            nowFavorite ? $"已将《{_item.Title}》加入收藏" : $"已从收藏中移除《{_item.Title}》",
            nowFavorite ? InfoBarSeverity.Success : InfoBarSeverity.Informational);
    }

    private void UpdateFavoriteUi()
    {
        if (_item is null)
        {
            return;
        }

        var isFavorite = App.Store.IsFavorite(_item.Id);
        var accent = (Brush)Application.Current.Resources["AccentBrush"];
        var warm = (Brush)Application.Current.Resources["WarmBrush"];
        var primary = (Brush)Application.Current.Resources["TextPrimaryBrush"];

        FavoriteIcon.Glyph = isFavorite ? "\uE735" : "\uE734";
        FavoriteLabel.Text = isFavorite ? "已收藏" : "收藏";
        FavoriteIcon.Foreground = isFavorite ? warm : primary;
        FavoriteButton.Foreground = isFavorite ? accent : primary;
        FavoriteButton.Background = isFavorite
            ? (Brush)Application.Current.Resources["AccentSoftBrush"]
            : new SolidColorBrush(Color.FromArgb(255, 19, 32, 54));
        FavoriteButton.BorderBrush = isFavorite
            ? accent
            : new SolidColorBrush(Color.FromArgb(255, 42, 60, 89));
    }

    private void ShowNotice(string message, InfoBarSeverity severity)
    {
        Notice.Message = message;
        Notice.Severity = severity;
        Notice.IsOpen = true;

        _noticeTimer ??= DispatcherQueue.CreateTimer();
        _noticeTimer.Stop();
        _noticeTimer.Interval = TimeSpan.FromSeconds(3);
        _noticeTimer.IsRepeating = false;
        _noticeTimer.Tick -= NoticeTimer_Tick;
        _noticeTimer.Tick += NoticeTimer_Tick;
        _noticeTimer.Start();
    }

    private void NoticeTimer_Tick(DispatcherQueueTimer sender, object args)
    {
        Notice.IsOpen = false;
    }

    private void PlayTop_Click(object sender, RoutedEventArgs e)
    {
        if (_sources.Count > 0)
        {
            PlaySource(_sources[0]);
        }
    }

    private void SourcePlay_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: SourceCandidate source })
        {
            PlaySource(source);
        }
    }

    private void PlaySource(SourceCandidate source)
    {
        if (_item is null)
        {
            return;
        }

        App.Shell.Navigate("player", new PlaybackStartRequest(_item, source, CurrentSeason, CurrentEpisode));
    }

    private void Back_Click(object sender, RoutedEventArgs e) => App.Shell.GoBack("home");

    internal IReadOnlyList<string> SourceIdsForSmoke => _sources.Select(source => source.Id).ToList();

    internal bool SourceLoadingForSmoke => _sourceLoading;

    internal string? SourceErrorForSmoke => _sourceError;

    internal int SourceCountForSmoke => _sources.Count;

    internal IReadOnlyList<SourceCandidate> SourcesForSmoke => _sources;

    internal string? MediaIdForSmoke => _item?.Id;

    internal string? TitleForSmoke => _item?.Title;

    internal void ScrollToSourcesForSmoke() => PageScroll.ChangeView(null, 420, null, true);

    internal void ToggleFavoriteForSmoke() => ToggleFavorite();

    internal void SortBySeedersForSmoke()
    {
        SortCombo.SelectedIndex = 0;
        ApplySort();
        UpdateSourceArea();
    }

    internal void SortByQualityForSmoke()
    {
        SortCombo.SelectedIndex = 1;
        ApplySort();
        UpdateSourceArea();
    }

    internal void PlaySourceForSmoke(string sourceId)
    {
        var source = _allSources.FirstOrDefault(candidate =>
                         candidate.Id.Equals(sourceId, StringComparison.OrdinalIgnoreCase))
                     ?? _sources.FirstOrDefault(candidate =>
                         candidate.Id.Equals(sourceId, StringComparison.OrdinalIgnoreCase));
        if (source is not null)
        {
            PlaySource(source);
        }
    }
}
