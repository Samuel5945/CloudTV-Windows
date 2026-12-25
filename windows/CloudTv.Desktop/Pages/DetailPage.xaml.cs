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
    private List<SourceCandidate> _sources = [];
    private DispatcherQueueTimer? _noticeTimer;

    public DetailPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        _item = e.Parameter is string id ? App.Catalog.Find(id) : null;
        if (_item is null)
        {
            App.Shell.Navigate("home");
            return;
        }

        BindItem(_item);
        SortCombo.SelectedIndex = 0;
        RefreshSources();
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
        CastText.Text = item.CastLine;
        GenreRepeater.ItemsSource = item.Genres;

        HighlightText.Text = item.Highlight;
        HighlightChip.Visibility = string.IsNullOrWhiteSpace(item.Highlight) ? Visibility.Collapsed : Visibility.Visible;

        EpisodeBadge.Visibility = item.IsSeries ? Visibility.Visible : Visibility.Collapsed;
        EpisodeBadgeText.Text = "第 1 季 · 第 1 集（演示）";

        UpdateFavoriteUi();
    }

    private void RefreshSources()
    {
        if (_item is null)
        {
            return;
        }

        var bySeeders = SortCombo.SelectedIndex == 1;
        _sources = DemoSourceCatalog.Sorted(_item, bySeeders);
        SourceRepeater.ItemsSource = _sources;
        SourceSubtitle.Text = bySeeders
            ? $"共 {_sources.Count} 个演示候选 · 按做种数从高到低"
            : $"共 {_sources.Count} 个演示候选 · 按画质评分从高到低";
        SourceHint.Text = $"{_sources.Count} 个候选";
    }

    private void SortCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_item is not null)
        {
            RefreshSources();
        }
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

        App.Store.RecordPlayback(_item.Id, source.Id);
        App.Shell.Navigate("player", new PlaybackRequest(_item.Id, source.Id));
    }

    private void Back_Click(object sender, RoutedEventArgs e) => App.Shell.GoBack("home");

    internal void ScrollToSourcesForSmoke() => PageScroll.ChangeView(null, 420, null, true);

    internal void ToggleFavoriteForSmoke() => ToggleFavorite();

    internal IReadOnlyList<string> SourceIdsForSmoke => _sources.Select(source => source.Id).ToList();

    internal void SortBySeedersForSmoke() => SortCombo.SelectedIndex = 1;

    internal void PlaySourceForSmoke(string sourceId)
    {
        if (_item is not null)
        {
            var source = DemoSourceCatalog.Find(_item, sourceId);
            if (source is not null)
            {
                PlaySource(source);
            }
        }
    }
}
