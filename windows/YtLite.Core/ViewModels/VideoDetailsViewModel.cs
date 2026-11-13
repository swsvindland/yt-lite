using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>
/// One video's details: the pane beside a grid ("Selected video" in the
/// Desktop design) and the part of the Watch page under the player.
/// </summary>
public sealed partial class VideoDetailsViewModel : ObservableObject, IRecipient<SubscriptionsChangedMessage>
{
    private readonly CoreService _app;

    public VideoDetailsViewModel(CoreService app)
    {
        _app = app;
        WeakReferenceMessenger.Default.Register(this);
    }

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

    /// <summary>Views, likes and estimated dislikes: slots only, until the core provides them.</summary>
    public VideoStats Stats => VideoStats.Unknown;

    /// <summary>The core doesn't fetch video descriptions yet.</summary>
    public string? Description => null;

    public bool HasDescription => !string.IsNullOrEmpty(Description);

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
