using CommunityToolkit.Mvvm.ComponentModel;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>A channel in a list (search results, the channels you subscribe to).</summary>
public sealed partial class ChannelItem(Channel channel) : ObservableObject
{
    [ObservableProperty] public partial Channel Channel { get; set; } = channel;

    public string Id => Channel.Id;

    public string Title => Channel.Title;

    public string Initial => VideoText.Initial(Channel.Title);

    public string? AvatarUrl => Channel.AvatarUrl;

    public bool HasAvatar => !string.IsNullOrEmpty(Channel.AvatarUrl);

    /// <summary>"@3blue1brown · 8.8M subscribers · 247 videos".</summary>
    public string Facts => string.Join(" · ", new[] { Channel.Handle, VideoText.ChannelFacts(Channel) }.Where(s => !string.IsNullOrEmpty(s)));

    public bool IsSubscribed => Channel.Subscribed;

    /// <summary>Looks mass-produced (young, two or more uploads a week).</summary>
    public bool LowEffort => Channel.LowEffort;

    partial void OnChannelChanged(Channel value) => OnPropertyChanged(string.Empty);
}
