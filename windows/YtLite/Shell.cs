using YtLite.Interop;
using YtLite.ViewModels;

namespace YtLite;

/// <summary>Each section's view model, so a section keeps its state while you're elsewhere.</summary>
public sealed class Shell(CoreService core)
{
    private readonly LinkedList<ChannelViewModel> _channels = new();

    public FeedViewModel Subscriptions { get; } = new(core, Feed.Subscriptions);

    public FeedViewModel ForYou { get; } = new(core, Feed.ForYou);

    public ExploreViewModel Explore { get; } = new(core);

    public SearchViewModel Search { get; } = new(core);

    public HistoryViewModel History { get; } = new(core);

    public DownloadsViewModel Downloads { get; } = new(core);

    public ChannelsViewModel Channels { get; } = new(core);

    public SettingsViewModel Settings { get; } = new(core);

    /// <summary>
    /// A channel's page; the last few are kept so Back doesn't load them again.
    /// <paramref name="fresh"/> is false when it came from the cache.
    /// </summary>
    public ChannelViewModel Channel(string id, string title, out bool fresh)
    {
        var cached = _channels.FirstOrDefault(c => c.ChannelId == id);
        if (cached is not null)
        {
            _channels.Remove(cached);
            _channels.AddFirst(cached);
            fresh = false;
            return cached;
        }
        var vm = new ChannelViewModel(core, id, title);
        _channels.AddFirst(vm);
        while (_channels.Count > 6)
        {
            _channels.RemoveLast();
        }
        fresh = true;
        return vm;
    }
}
