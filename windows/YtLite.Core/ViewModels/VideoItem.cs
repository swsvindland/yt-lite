using CommunityToolkit.Mvvm.ComponentModel;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>A video card in a grid. Its <see cref="Video"/> is swapped in place when watched state or progress change.</summary>
public sealed partial class VideoItem(Video video, bool showWatchedTime = false) : ObservableObject
{
    [ObservableProperty] public partial Video Video { get; set; } = video;

    /// <summary>History: "watched 2 hours ago" instead of when it was published.</summary>
    public bool ShowWatchedTime { get; } = showWatchedTime;

    public string Id => Video.Id;

    public string Title => Video.Title;

    public string ChannelName => Video.Channel;

    public string ChannelInitial => VideoText.Initial(Video.Channel);

    public string Thumbnail => VideoText.ThumbnailUrl(Video.Id);

    public string? Duration => VideoText.Duration(Video);

    public bool HasDuration => Duration is not null;

    /// <summary>Watched videos show a full bar.</summary>
    public bool HasProgress => Video.Watched || Video.Progress is > 0;

    /// <summary>0–100, for a ProgressBar.</summary>
    public double ProgressPercent => Video.Watched ? 100 : (Video.Progress ?? 0) * 100;

    /// <summary>Watched cards fade back.</summary>
    public double CardOpacity => Video.Watched ? 0.55 : 1.0;

    /// <summary>"3 days ago"; in History, "watched 2 hours ago". (View counts: not in the core yet.)</summary>
    public string Meta => ShowWatchedTime ? VideoText.WatchedAgo(Video) ?? VideoText.Age(Video) : VideoText.Age(Video);

    /// <summary>"Bench Notes · 3 days ago", for lists without a channel column.</summary>
    public string ChannelAndMeta => $"{Video.Channel} · {Meta}";

    public bool IsOffline => Video.Offline != Offline.No;

    /// <summary>Segoe Fluent Icons glyph for the badge on the thumbnail.</summary>
    public string OfflineGlyph => Video.Offline switch
    {
        Offline.Saved or Offline.Smart => "\uE896", // Download
        Offline.Queued => "\uE118", // Downloading
        Offline.Failed => "\uE783", // Error
        _ => "",
    };

    public string OfflineLabel => Video.Offline switch
    {
        Offline.Saved => "Downloaded",
        Offline.Smart => "Smart download",
        Offline.Queued => "Downloading",
        Offline.Failed => "Download failed",
        _ => "",
    };

    // Every other property derives from Video.
    partial void OnVideoChanged(Video value) => OnPropertyChanged(string.Empty);
}
