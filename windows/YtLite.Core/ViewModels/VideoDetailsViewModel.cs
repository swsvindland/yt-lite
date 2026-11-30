using System.Net.NetworkInformation;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>Where a video's details (stats, date, description) are.</summary>
public enum DetailsState
{
    Loading,
    Loaded,
    Failed,
    Offline,
}

/// <summary>
/// One video's details: the pane beside a grid ("Selected video" in the
/// Desktop design) and the part of the Watch page under the player.
/// </summary>
public sealed partial class VideoDetailsViewModel : ObservableObject, IRecipient<SubscriptionsChangedMessage>
{
    private readonly CoreService _app;

    /// <summary>The video whose details were last asked for, and that load.</summary>
    private string? _infoFor;
    private CancellationTokenSource? _infoLoad;

    public VideoDetailsViewModel(CoreService app)
    {
        _app = app;
        Stats = VideoStats.Unknown;
        DescriptionParts = [];
        WeakReferenceMessenger.Default.Register(this);
    }

    /// <summary>
    /// Wait for the selection to settle (0.4 s) before fetching details: the pane
    /// beside a grid, so arrowing through it doesn't fetch every video passed.
    /// </summary>
    public bool DebounceSelection { get; init; }

    [ObservableProperty] public partial Video? Video { get; set; }

    /// <summary>What plays after it (the rest of the list it was picked from).</summary>
    public IReadOnlyList<Video> UpNext { get; set; } = [];

    [ObservableProperty] public partial bool IsSubscribed { get; set; }

    public bool HasVideo => Video is not null;

    public string Title => Video?.Title ?? "";

    public string ChannelName => Video?.Channel ?? "";

    public string ChannelInitial => VideoText.Initial(ChannelName);

    public bool CanOpenChannel => !string.IsNullOrEmpty(Video?.ChannelId);

    /// <summary>"184K subscribers", if yt-lite knows (channels you subscribe to).</summary>
    public string? SubscribersText =>
        Video is { } v && _app.SubscribedChannel(v.ChannelId)?.Subscribers is ulong n ? $"{VideoText.Compact(n)} subscribers" : null;

    public bool HasSubscribers => SubscribersText is not null;

    /// <summary>"Bench Notes · 184K subscribers · 3 days ago".</summary>
    public string ChannelLine => Video is { } v
        ? string.Join(" · ", new[] { v.Channel, SubscribersText, VideoText.Age(v) }.Where(s => !string.IsNullOrEmpty(s)))
        : "";

    /// <summary>"Published 8 Nov 2026 · 3 days ago".</summary>
    public string PublishedLine => Video is { } v ? VideoText.Published(v) : "";

    public string Thumbnail => Video is { } v ? VideoText.LargeThumbnailUrl(v.Id) : "";

    public bool HasProgress => Video is { } v && (v.Watched || v.Progress is > 0);

    public double ProgressPercent => Video is { } v ? (v.Watched ? 100 : (v.Progress ?? 0) * 100) : 0;

    public double? ResumeSeconds => Video is { } v ? VideoText.ResumeSeconds(v) : null;

    /// <summary>"Resume at 12:58", "Play", "Watch live".</summary>
    public string PlayLabel => ResumeSeconds is double r ? $"Resume at {VideoText.Clock(r)}" : Video?.Live == true ? "Watch live" : "Play";

    public bool CanStartOver => ResumeSeconds is not null;

    /// <summary>Views, likes and estimated dislikes (unknown until the details load).</summary>
    [ObservableProperty] public partial VideoStats Stats { get; set; }

    /// <summary>The description: plain text, web links and timestamps.</summary>
    [ObservableProperty] public partial IReadOnlyList<DescriptionPart> DescriptionParts { get; set; }

    /// <summary>As YouTube writes it: "Apr 23, 2005", "Premiered Apr 23, 2005".</summary>
    [ObservableProperty] public partial string? DateText { get; set; }

    [ObservableProperty] public partial DetailsState InfoState { get; set; }

    public bool HasDescription => DescriptionParts.Any(p => !string.IsNullOrWhiteSpace(p.Text));

    public bool HasDateText => DateText is not null;

    public bool IsInfoLoading => InfoState == DetailsState.Loading;

    public bool HasInfoMessage => InfoState is DetailsState.Failed or DetailsState.Offline;

    public string InfoMessage => InfoState == DetailsState.Offline ? "Details need a connection" : "Couldn't load details";

    public bool CanRetryInfo => InfoState == DetailsState.Failed;

    public string SubscribeLabel => IsSubscribed ? "Subscribed" : "Subscribe";

    public string WatchedLabel => Video?.Watched == true ? "Mark as unwatched" : "Mark as watched";

    /// <summary>The Watch artboard's short labels.</summary>
    public string WatchedShortLabel => Video?.Watched == true ? "Unwatch" : "Watched";

    public string DownloadLabel => Video?.Offline switch
    {
        Offline.Queued => "Cancel download",
        Offline.Failed => "Retry download",
        Offline.Saved or Offline.Smart => "Remove download",
        _ => "Download",
    };

    public string DownloadShortLabel => Video?.Offline switch
    {
        Offline.Queued => "Downloading",
        Offline.Failed => "Retry",
        Offline.Saved or Offline.Smart => "Downloaded",
        _ => "Download",
    };

    public string WatchUrl => Video is { } v ? VideoText.WatchUrl(v.Id) : "";

    partial void OnVideoChanged(Video? value)
    {
        IsSubscribed = value is not null && _app.IsSubscribed(value.ChannelId);
        OnPropertyChanged(string.Empty);
        LoadInfo(value, force: false);
    }

    partial void OnInfoStateChanged(DetailsState value)
    {
        OnPropertyChanged(nameof(IsInfoLoading));
        OnPropertyChanged(nameof(HasInfoMessage));
        OnPropertyChanged(nameof(InfoMessage));
        OnPropertyChanged(nameof(CanRetryInfo));
    }

    partial void OnDescriptionPartsChanged(IReadOnlyList<DescriptionPart> value) => OnPropertyChanged(nameof(HasDescription));

    partial void OnDateTextChanged(string? value) => OnPropertyChanged(nameof(HasDateText));

    /// <summary>
    /// Fetches the details for a newly shown video. The same video again (a list
    /// reloading with fresh progress) keeps what it has; a result for a video no
    /// longer shown is dropped.
    /// </summary>
    private void LoadInfo(Video? video, bool force)
    {
        if (!force && video?.Id == _infoFor)
        {
            return;
        }
        _infoFor = video?.Id;
        _infoLoad?.Cancel();
        Stats = VideoStats.Unknown;
        DescriptionParts = [];
        DateText = null;
        if (video is null)
        {
            InfoState = DetailsState.Loaded;
            return;
        }
        InfoState = DetailsState.Loading;
        var load = _infoLoad = new CancellationTokenSource();
        _ = LoadInfoAsync(video.Id, load.Token);
    }

    private async Task LoadInfoAsync(string id, CancellationToken cancel)
    {
        try
        {
            if (DebounceSelection)
            {
                await Task.Delay(TimeSpan.FromMilliseconds(400), cancel);
            }
            var info = await _app.VideoInfoAsync(id);
            if (cancel.IsCancellationRequested)
            {
                return;
            }
            Stats = VideoStats.From(info, live: Video?.Live == true);
            DescriptionParts = info.Description;
            DateText = info.DateText;
            InfoState = DetailsState.Loaded;
        }
        catch (OperationCanceledException)
        {
        }
        catch (Exception)
        {
            if (!cancel.IsCancellationRequested)
            {
                InfoState = NetworkInterface.GetIsNetworkAvailable() ? DetailsState.Failed : DetailsState.Offline;
            }
        }
    }

    [RelayCommand]
    private void RetryInfo() => LoadInfo(Video, force: true);

    /// <summary>
    /// A timestamp in the description: seeks there if this video is playing,
    /// otherwise plays it (not audio only) from there.
    /// </summary>
    public Task SeekAsync(uint secs)
    {
        if (Video is not { } v)
        {
            return Task.CompletedTask;
        }
        if (AppServices.Watch.Current?.Id == v.Id && AppServices.Host.Player.SeekTo(secs))
        {
            return Task.CompletedTask;
        }
        return AppServices.Watch.PlayAsync(v, false, false, UpNext, startAt: secs);
    }

    partial void OnIsSubscribedChanged(bool value)
    {
        OnPropertyChanged(nameof(SubscribeLabel));
        OnPropertyChanged(nameof(SubscribersText));
        OnPropertyChanged(nameof(HasSubscribers));
        OnPropertyChanged(nameof(ChannelLine));
    }

    public void Receive(SubscriptionsChangedMessage message)
    {
        if (Video?.ChannelId == message.ChannelId)
        {
            IsSubscribed = message.Subscribed;
        }
    }

    [RelayCommand]
    private Task Play() => Video is { } v ? AppServices.Watch.PlayAsync(v, null, false, UpNext) : Task.CompletedTask;

    [RelayCommand]
    private Task StartOver() => Video is { } v ? AppServices.Watch.PlayAsync(v, null, true, UpNext) : Task.CompletedTask;

    /// <summary>Just the sound (podcasts).</summary>
    [RelayCommand]
    private Task Listen() => Video is { } v ? AppServices.Watch.PlayAsync(v, true, false, UpNext) : Task.CompletedTask;

    [RelayCommand]
    private void OpenChannel()
    {
        if (Video is { ChannelId.Length: > 0 } v)
        {
            AppServices.Host.ShowChannel(v.ChannelId, v.Channel);
        }
    }

    [RelayCommand]
    private Task ToggleWatched() => Video is { } v ? _app.SetWatchedAsync(v, !v.Watched) : Task.CompletedTask;

    [RelayCommand]
    private void CopyLink()
    {
        if (Video is not null)
        {
            AppServices.Host.CopyText(WatchUrl);
        }
    }

    [RelayCommand]
    private Task OpenInBrowser() => Video is not null ? AppServices.Host.LaunchAsync(WatchUrl) : Task.CompletedTask;

    [RelayCommand]
    private Task ToggleDownload() => Video switch
    {
        null => Task.CompletedTask,
        { Offline: Offline.Queued or Offline.Saved or Offline.Smart } v => _app.RemoveDownloadAsync(v.Id),
        var v => _app.DownloadAsync(v, _app.Settings.AudioOnly),
    };

    [RelayCommand]
    private async Task ToggleSubscribe()
    {
        if (Video is { ChannelId.Length: > 0 } v)
        {
            await _app.SetSubscribedAsync(_app.ChannelOf(v), !IsSubscribed);
        }
    }
}
