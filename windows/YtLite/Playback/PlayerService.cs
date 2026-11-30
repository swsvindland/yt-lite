using Microsoft.UI.Dispatching;
using Windows.Media;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Media.Streaming.Adaptive;
using Windows.Storage.Streams;
using YtLite.Interop;

namespace YtLite.Playback;

/// <summary>
/// The one WinRT <see cref="MediaPlayer"/>: HLS through
/// <see cref="AdaptiveMediaSource"/>, downloads from their file, the
/// resume point, progress saving (so the core can resume and mark watched)
/// and the Windows media flyout / media keys (System Media Transport
/// Controls, through the player's CommandManager).
/// The Watch page shows it in a MediaPlayerElement; it keeps playing while
/// you browse, under the now-playing bar.
/// </summary>
public sealed class PlayerService : IVideoPlayer, IDisposable
{
    /// <summary>Often enough that little is lost if the app is killed.</summary>
    private static readonly TimeSpan SaveEvery = TimeSpan.FromSeconds(30);

    /// <summary>Start HLS at the best rendition up to this, rather than the lowest.</summary>
    private const uint InitialBitrateCap = 8_000_000;

    private readonly CoreService _app;
    private readonly DispatcherQueue _queue;
    private readonly DispatcherQueueTimer _saveTimer;
    private Video? _video;
    private bool _live;
    private bool _opened;
    private int _generation;

    public PlayerService(CoreService app)
    {
        _app = app;
        _queue = DispatcherQueue.GetForCurrentThread();
        Player = new MediaPlayer
        {
            AutoPlay = true,
            Volume = Math.Clamp(app.Settings.Volume, 0, 1),
            AudioCategory = MediaPlayerAudioCategory.Movie,
        };
        // Play/pause from the flyout and media keys come for free; Next plays Up next.
        Player.CommandManager.IsEnabled = true;
        Player.CommandManager.NextBehavior.EnablingRule = MediaCommandEnablingRule.Never;
        Player.CommandManager.PreviousBehavior.EnablingRule = MediaCommandEnablingRule.Never;
        Player.CommandManager.NextReceived += (manager, e) =>
        {
            e.Handled = true;
            _queue.TryEnqueue(() => _ = AppServices.Watch.PlayNext());
        };

        Player.MediaOpened += (_, _) => _queue.TryEnqueue(() => _opened = true);
        Player.MediaEnded += (_, _) => _queue.TryEnqueue(() => Save(refresh: true));
        Player.MediaFailed += (_, e) =>
        {
            var message = string.IsNullOrEmpty(e.ErrorMessage) ? e.Error.ToString() : e.ErrorMessage;
            _queue.TryEnqueue(() => AppServices.Watch.Failure = $"Playback failed: {message}");
        };
        Player.PlaybackSession.PlaybackStateChanged += (session, _) =>
        {
            var state = session.PlaybackState;
            _queue.TryEnqueue(() => OnStateChanged(state));
        };
        Player.VolumeChanged += (player, _) =>
        {
            var volume = player.Volume;
            _queue.TryEnqueue(() => _app.Settings.Volume = volume);
        };

        _saveTimer = _queue.CreateTimer();
        _saveTimer.Interval = SaveEvery;
        _saveTimer.Tick += (_, _) => Save(refresh: false);
    }

    public MediaPlayer Player { get; }

    public Video? Current => _video;

    public bool IsPlaying => Player.PlaybackSession.PlaybackState is MediaPlaybackState.Playing or MediaPlaybackState.Buffering or MediaPlaybackState.Opening;

    public async void Open(Playable playable, Video video)
    {
        // Where the previous one got to.
        Save(refresh: true);
        var generation = ++_generation;
        _video = video;
        _live = playable.IsLive;
        _opened = false;

        MediaSource source;
        try
        {
            source = await CreateSourceAsync(playable);
        }
        catch (Exception e)
        {
            if (generation == _generation)
            {
                AppServices.Watch.Failure = $"Couldn't open the stream: {e.Message}";
            }
            return;
        }
        if (generation != _generation)
        {
            source.Dispose();
            return;
        }

        var item = playable.StartSecs > 1
            ? new MediaPlaybackItem(source, TimeSpan.FromSeconds(playable.StartSecs))
            : new MediaPlaybackItem(source);
        ApplyDisplayProperties(item, playable, video);
        if (playable.AudioOnly && playable.Offline)
        {
            // A downloaded MP4 still has its picture: don't decode it.
            item.VideoTracksChanged += (sender, _) =>
            {
                try
                {
                    sender.VideoTracks.SelectedIndex = -1;
                }
                catch (ArgumentException)
                {
                    // Not supported for this file; the page shows the thumbnail anyway.
                }
            };
        }

        var upNext = AppServices.Watch.HasUpNext;
        Player.CommandManager.NextBehavior.EnablingRule = upNext ? MediaCommandEnablingRule.Always : MediaCommandEnablingRule.Never;
        Player.Source = item;
        Player.Play();
        _saveTimer.Start();
    }

    public void TogglePlayPause()
    {
        if (Player.Source is null)
        {
            return;
        }
        if (Player.PlaybackSession.PlaybackState == MediaPlaybackState.Playing)
        {
            Player.Pause();
        }
        else
        {
            Player.Play();
        }
    }

    public void SeekBy(TimeSpan delta)
    {
        var session = Player.PlaybackSession;
        if (!session.CanSeek)
        {
            return;
        }
        var target = session.Position + delta;
        var end = session.NaturalDuration;
        session.Position = target < TimeSpan.Zero ? TimeSpan.Zero : end > TimeSpan.Zero && target > end ? end : target;
    }

    public bool SeekTo(double secs)
    {
        var session = Player.PlaybackSession;
        if (Current is null || !session.CanSeek)
        {
            return false;
        }
        var end = session.NaturalDuration;
        var target = TimeSpan.FromSeconds(secs);
        session.Position = end > TimeSpan.Zero && target > end ? end : target;
        return true;
    }

    public void Stop()
    {
        Save(refresh: true);
        _generation++;
        _saveTimer.Stop();
        Player.Pause();
        Player.Source = null;
        _video = null;
        _opened = false;
        AppServices.Watch.IsPlaying = false;
    }

    /// <summary>The window is closing: save synchronously, there's no later.</summary>
    public void SaveNow()
    {
        if (CurrentTimes() is { } t && _video is { } v)
        {
            try
            {
                _app.Core?.SaveProgress(v.Id, t.Position, t.Duration);
            }
            catch (Exception)
            {
                // Nothing to tell anyone on the way out.
            }
        }
    }

    private async Task<MediaSource> CreateSourceAsync(Playable playable)
    {
        var uri = new Uri(playable.Url);
        if (playable.Offline || uri.IsFile)
        {
            return MediaSource.CreateFromUri(uri);
        }
        var result = await AdaptiveMediaSource.CreateFromUriAsync(uri);
        if (result.Status != AdaptiveMediaSourceCreationStatus.Success)
        {
            // MediaSource can often still open what AdaptiveMediaSource won't.
            System.Diagnostics.Debug.WriteLine($"AdaptiveMediaSource: {result.Status} {result.ExtendedError?.Message}");
            return MediaSource.CreateFromUri(uri);
        }
        var adaptive = result.MediaSource;
        var bitrates = adaptive.AvailableBitrates;
        if (bitrates.Count > 0)
        {
            var best = bitrates.Where(b => b <= InitialBitrateCap).DefaultIfEmpty(bitrates.Min()).Max();
            adaptive.InitialBitrate = best;
        }
        return MediaSource.CreateFromAdaptiveMediaSource(adaptive);
    }

    /// <summary>What the Windows media flyout shows.</summary>
    private static void ApplyDisplayProperties(MediaPlaybackItem item, Playable playable, Video video)
    {
        var props = item.GetDisplayProperties();
        if (playable.AudioOnly)
        {
            props.Type = MediaPlaybackType.Music;
            props.MusicProperties.Title = video.Title;
            props.MusicProperties.Artist = video.Channel;
        }
        else
        {
            props.Type = MediaPlaybackType.Video;
            props.VideoProperties.Title = video.Title;
            props.VideoProperties.Subtitle = video.Channel;
        }
        props.Thumbnail = RandomAccessStreamReference.CreateFromUri(new Uri(VideoText.FlyoutThumbnailUrl(video.Id)));
        item.ApplyDisplayProperties(props);
    }

    private void OnStateChanged(MediaPlaybackState state)
    {
        AppServices.Watch.IsPlaying = state is MediaPlaybackState.Playing or MediaPlaybackState.Buffering or MediaPlaybackState.Opening;
        if (state == MediaPlaybackState.Paused)
        {
            // By you, the media keys, unplugged headphones, or the end.
            Save(refresh: true);
        }
    }

    /// <summary>Position and length, once the video has opened (before that it's 0, which would erase the resume point).</summary>
    private (double Position, double? Duration)? CurrentTimes()
    {
        if (_video is null || _live || !_opened)
        {
            return null;
        }
        var session = Player.PlaybackSession;
        if (session.PlaybackState is MediaPlaybackState.None or MediaPlaybackState.Opening)
        {
            return null;
        }
        var duration = session.NaturalDuration.TotalSeconds;
        return (session.Position.TotalSeconds, duration > 0 ? duration : null);
    }

    private void Save(bool refresh)
    {
        if (CurrentTimes() is { } t && _video is { } v)
        {
            _ = _app.SaveProgressAsync(v.Id, t.Position, t.Duration, refresh);
        }
    }

    public void Dispose()
    {
        _saveTimer.Stop();
        Player.Dispose();
    }
}
