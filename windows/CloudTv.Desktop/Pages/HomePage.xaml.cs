using CloudTv.Desktop.Models;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using Windows.UI;

namespace CloudTv.Desktop.Pages;

public sealed partial class HomePage : Page
{
    private IReadOnlyList<MediaItem> _heroes = [];
    private int _heroIndex;

    public HomePage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);

        _heroes = App.Catalog.Featured.Count > 0 ? App.Catalog.Featured : App.Catalog.Items;
        if (_heroIndex >= _heroes.Count)
        {
            _heroIndex = 0;
        }

        MoviesRepeater.ItemsSource = App.Catalog.Movies;
        SeriesRepeater.ItemsSource = App.Catalog.Series;
        ShowHero();
        RefreshPersonalRows();
    }

    private void RefreshPersonalRows()
    {
        var recent = App.Store.State.History
            .Select(record => App.Catalog.Find(record.MediaId))
            .OfType<MediaItem>()
            .Take(8)
            .ToList();
        ContinueRepeater.ItemsSource = recent;
        ContinueSection.Visibility = recent.Count > 0 ? Visibility.Visible : Visibility.Collapsed;

        var favorites = App.Store.State.Favorites
            .Select(id => App.Catalog.Find(id))
            .OfType<MediaItem>()
            .ToList();
        FavoritesRepeater.ItemsSource = favorites;
        FavoriteSection.Visibility = favorites.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void ShowHero()
    {
        if (_heroes.Count == 0)
        {
            return;
        }

        var item = _heroes[_heroIndex];
        HeroImage.Source = item.BackdropImage;
        HeroKicker.Text = $"编辑精选 · {item.Highlight}";
        HeroTitle.Text = item.Title;
        HeroMeta.Text = $"{item.OriginalTitle}  ·  {item.MetaLine}";
        HeroOverview.Text = item.Overview;
        HeroRating.Text = item.RatingText;
        RebuildHeroDots();
    }

    private void RebuildHeroDots()
    {
        HeroDots.Children.Clear();
        var accent = (Brush)Application.Current.Resources["AccentBrush"];

        for (var i = 0; i < _heroes.Count; i++)
        {
            var isActive = i == _heroIndex;
            var pip = new Border
            {
                Width = isActive ? 22 : 7,
                Height = 7,
                CornerRadius = new CornerRadius(4),
                Background = isActive
                    ? accent
                    : new SolidColorBrush(Color.FromArgb(120, 255, 255, 255)),
            };
            var dot = new Button
            {
                Content = pip,
                Tag = i,
                Padding = new Thickness(0),
                Style = (Style)Application.Current.Resources["CardButtonStyle"],
            };
            AutomationProperties.SetName(dot, $"精选 {i + 1}");
            dot.Click += HeroDot_Click;
            HeroDots.Children.Add(dot);
        }
    }

    private void HeroDot_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: int index } && index >= 0 && index < _heroes.Count)
        {
            _heroIndex = index;
            ShowHero();
        }
    }

    private void HeroDetail_Click(object sender, RoutedEventArgs e)
    {
        if (_heroes.Count > 0)
        {
            App.Shell.Navigate("detail", _heroes[_heroIndex].Id);
        }
    }

    private void HeroShuffle_Click(object sender, RoutedEventArgs e)
    {
        if (_heroes.Count == 0)
        {
            return;
        }

        _heroIndex = (_heroIndex + 1) % _heroes.Count;
        ShowHero();
    }

    private void GoSearch_Click(object sender, RoutedEventArgs e) => App.Shell.Navigate("search");

    private void ViewAllMovies_Click(object sender, RoutedEventArgs e) =>
        App.Shell.Navigate("search", new SearchRequest(Kind: "movie"));

    private void ViewAllSeries_Click(object sender, RoutedEventArgs e) =>
        App.Shell.Navigate("search", new SearchRequest(Kind: "series"));

    internal void ScrollForSmoke(double offset) => PageScroll.ChangeView(null, offset, null, true);
}
