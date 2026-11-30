using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>
/// The Watch page: what's playing, its details and what's up next. There is
/// one, shared by every list (Play) and the now-playing bar.
/// </summary>
public sealed partial class WatchViewModel : ObservableObject, IRecipient<ListsChangedMessage>
{
    private readonly CoreService _app;
    private readonly IAppHost _host;
    private int _generation;

    public WatchViewModel(CoreService app, IAppHost host)
    {
        _app = app;
        _host = host;
        Details = new VideoDetailsViewModel(app);
        WeakReferenceMessenger.Default.Register(this);
    }

    public VideoDetailsViewModel Details { get; }

    public ObservableCollection<VideoItem> UpNext { get; } = [];

    public Video? Current => Details.Video;

    /// <summary>Something is loaded in the player (the now-playing bar shows it elsewhere).</summary>
    [ObservableProperty] public partial bool HasVideo { get; set; }

    /// <summary>Finding the stream.</summary>
    [ObservableProperty] public partial bool IsResolving { get; set; }

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(HasFailure))]
    public partial string? Failure { get; set; }

    /// <summary>Playing just the sound: the page shows the thumbnail instead of video.</summary>
    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(ListenLabel), nameof(ListenGlyph))]
    public partial bool IsAudioOnly { get; set; }

    /// <summary>The Watch page's Listen tile switches to the other kind of stream.</summary>
    public string ListenLabel => IsAudioOnly ? "Watch video" : "Listen";

    public string ListenGlyph => IsAudioOnly ? "\uE714" : "\uE7F6"; // Video, Headphone

    /// <summary>Set by the player.</summary>
    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(PlayPauseGlyph))]
    public partial bool IsPlaying { get; set; }

    public bool HasFailure => Failure is not null;

    public bool HasUpNext => UpNext.Count > 0;

    public string PlayPauseGlyph => IsPlaying ? "\uE769" : "\uE768"; // Pause, Play

    /// <summary>
    /// Resolves the stream (or the downloaded file) and starts it, at the
    /// resume point unless <paramref name="fromStart"/>.
    /// <paramref name="audioOnly"/>: null uses the Settings default.
    /// <paramref name="startAt"/> (seconds) overrides the resume point: a timestamp in the description.
    /// </summary>
    public async Task PlayAsync(Video video, bool? audioOnly, bool fromStart, IReadOnlyList<Video> upNext, double? startAt = null)
    {
        var generation = ++_generation;
        var wantAudio = audioOnly ?? _app.Settings.AudioOnly;
        var maxHeight = (uint)_app.Settings.MaxHeight;
        Details.UpNext = upNext;
        Details.Video = video;
        OnPropertyChanged(nameof(Current));
        UpNext.Clear();
        foreach (var v in upNext.Where(v => v.Id != video.Id))
        {
            UpNext.Add(new VideoItem(v));
        }
        OnPropertyChanged(nameof(HasUpNext));
        Failure = null;
        IsAudioOnly = wantAudio;
        IsResolving = true;
        HasVideo = true;
        _host.ShowWatch();
        try
        {
            var playable = await _app.Run(c => c.Play(video.Id, maxHeight, wantAudio, fromStart));
            if (generation != _generation)
            {
                return;
            }
            IsAudioOnly = playable.AudioOnly;
            if (startAt is double at)
            {
                playable = playable with { StartSecs = at };
            }
            _host.Player.Open(playable, video);
            // The core marked it played: History moves it to the top.
            _app.ListsChanged();
        }
        catch (Exception e)
        {
            if (generation == _generation)
            {
                Failure = VideoText.Describe(e);
            }
        }
        finally
        {
            if (generation == _generation)
            {
                IsResolving = false;
            }
        }
    }

    [RelayCommand]
    public Task PlayNext() => UpNext.Count > 0 ? PlayUpNext(UpNext[0]) : Task.CompletedTask;

    [RelayCommand]
    private Task PlayUpNext(VideoItem? item)
    {
        if (item is null)
        {
            return Task.CompletedTask;
        }
        var rest = UpNext.SkipWhile(i => i != item).Skip(1).Select(i => i.Video).ToList();
        return PlayAsync(item.Video, IsAudioOnly ? true : null, false, rest);
    }

    /// <summary>Plays again with the other kind of stream (video ⇄ sound only).</summary>
    [RelayCommand]
    private Task SwitchAudioOnly() =>
        Current is { } v ? PlayAsync(v, !IsAudioOnly, false, UpNext.Select(i => i.Video).ToList()) : Task.CompletedTask;

    [RelayCommand]
    private Task Retry() => Current is { } v ? PlayAsync(v, IsAudioOnly, false, UpNext.Select(i => i.Video).ToList()) : Task.CompletedTask;

    [RelayCommand]
    private void TogglePlayPause() => _host.Player.TogglePlayPause();

    [RelayCommand]
    private void ShowWatch() => _host.ShowWatch();

    /// <summary>Stops and unloads (the now-playing bar's ✕).</summary>
    [RelayCommand]
    public void Close()
    {
        _generation++;
        _host.Player.Stop();
        HasVideo = false;
        IsPlaying = false;
        IsResolving = false;
        Failure = null;
    }

    public async void Receive(ListsChangedMessage message)
    {
        var ids = (Current is { } v ? new[] { v.Id } : []).Concat(UpNext.Select(i => i.Id)).ToArray();
        if (ids.Length == 0)
        {
            return;
        }
        try
        {
            var byId = (await _app.Run(c => c.VideosById(ids))).GroupBy(x => x.Id).ToDictionary(g => g.Key, g => g.First());
            if (Current is { } current && byId.GetValueOrDefault(current.Id) is { } fresh && !Equals(fresh, current))
            {
                Details.Video = fresh;
                OnPropertyChanged(nameof(Current));
            }
            foreach (var item in UpNext)
            {
                if (byId.GetValueOrDefault(item.Id) is { } f && !Equals(f, item.Video))
                {
                    item.Video = f;
                }
            }
        }
        catch (Exception e)
        {
            System.Diagnostics.Debug.WriteLine($"refreshing the Watch page: {VideoText.Describe(e)}");
        }
    }
}
