using CloudTv.Desktop.Models;
using CloudTv.Desktop.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Windows.Media.Core;
using Windows.Media.Playback;

namespace CloudTv.Desktop.Pages;

public sealed partial class PlayerPage : Page
{
    private MediaItem? _item;
    private SourceCandidate? _source;
    private MediaPlayer? _mediaPlayer;

    public PlayerPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        if (e.Parameter is not PlaybackRequest request)
        {
            App.Shell.GoBack("home");
            return;
        }

        _item = App.Catalog.Find(request.MediaId);
        _source = _item is null ? null : DemoSourceCatalog.Find(_item, request.SourceId);
        if (_item is null || _source is null)
        {
            App.Shell.GoBack("home");
            return;
        }

        App.Store.RecordPlayback(_item.Id, _source.Id);
        BindPlaybackInfo();
        StartPlayback();
    }

    private void BindPlaybackInfo()
    {
        if (_item is null || _source is null)
        {
            return;
        }

        TitleText.Text = _item.Title;
        SubtitleText.Text = $"{_item.OriginalTitle}  ·  {_item.MetaLine}";
        ProviderBadge.Background = _source.ProviderBrush;
        ProviderGlyphText.Text = _source.ProviderGlyph;
        SourceNameText.Text = $"{_source.ProviderName} · {_source.Audio}";
        SourceMetricText.Text = _source.MetricText;
        SourceSizeText.Text = _source.SizeText;
        FileNameText.Text = _source.FileName;
    }

    private void StartPlayback()
    {
        var videoPath = Path.Combine(AppContext.BaseDirectory, "Assets", "Media", "sintel_trailer.mp4");
        if (!File.Exists(videoPath))
        {
            StatusText.Text = "找不到演示片段，请重新运行 windows/tools/fetch_media.py。";
            return;
        }

        try
        {
            var autoPlay = App.Store.State.Settings.AutoPlay;
            _mediaPlayer = new MediaPlayer
            {
                AutoPlay = autoPlay,
                IsLoopingEnabled = true,
                IsMuted = App.IsSmoke,
                Volume = 0.8,
            };
            _mediaPlayer.MediaOpened += MediaPlayer_MediaOpened;
            _mediaPlayer.MediaFailed += MediaPlayer_MediaFailed;
            PlayerElement.SetMediaPlayer(_mediaPlayer);
            _mediaPlayer.Source = MediaSource.CreateFromUri(new Uri(videoPath));
            if (autoPlay)
            {
                _mediaPlayer.Play();
            }
        }
        catch (Exception ex)
        {
            StatusText.Text = "演示片段无法播放：" + ex.Message;
            App.Log("Player start failed: " + ex);
        }
    }

    private void MediaPlayer_MediaOpened(MediaPlayer sender, object args)
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            StatusText.Text = "演示片段：Sintel Trailer · Blender Foundation · CC BY 3.0。真实片源与 libmpv 内核尚未接入。";
            App.Log($"MediaOpened: video={sender.PlaybackSession.NaturalVideoWidth}x{sender.PlaybackSession.NaturalVideoHeight}, duration={sender.PlaybackSession.NaturalDuration}");
        });
    }

    private void MediaPlayer_MediaFailed(MediaPlayer sender, MediaPlayerFailedEventArgs args)
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            StatusText.Text = $"演示片段播放失败：{args.ErrorMessage}";
        });
        App.Log($"MediaFailed: {args.Error} {args.ErrorMessage} {args.ExtendedErrorCode}");
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        base.OnNavigatedFrom(e);
        if (_mediaPlayer is not null)
        {
            var player = _mediaPlayer;
            _mediaPlayer = null;
            player.MediaOpened -= MediaPlayer_MediaOpened;
            player.MediaFailed -= MediaPlayer_MediaFailed;
            try { player.Pause(); } catch { /* page is leaving the tree */ }
            try { PlayerElement.SetMediaPlayer(null); } catch { /* detaching is best-effort */ }
            try { player.Source = null; } catch { /* the pipeline may already be closing */ }
        }
    }

    private void Back_Click(object sender, RoutedEventArgs e) => App.Shell.GoBack("home");

    private void ChooseSource_Click(object sender, RoutedEventArgs e)
    {
        if (_item is not null)
        {
            App.Shell.Navigate("detail", _item.Id);
        }
    }

    internal string PlaybackStateForSmoke => _mediaPlayer?.PlaybackSession.PlaybackState.ToString() ?? "none";

    internal uint NaturalVideoWidthForSmoke => _mediaPlayer?.PlaybackSession.NaturalVideoWidth ?? 0;

    internal double PositionSecondsForSmoke => _mediaPlayer?.PlaybackSession.Position.TotalSeconds ?? 0;

    internal void ShowControlsForSmoke()
    {
        try { PlayerElement.TransportControls?.Show(); } catch { /* cosmetic for the screenshot */ }
    }
}
