using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>A channel's page: header, About, subscribe, and its videos page by page.</summary>
public sealed partial class ChannelViewModel : VideoListViewModel, IRecipient<SubscriptionsChangedMessage>
{
    private readonly List<Video> _all = [];
    private string? _continuation;

    public ChannelViewModel(CoreService app, string channelId, string title) : base(app)
    {
        ChannelId = channelId;
        Channel = new Channel(channelId, title, null, null, null, null, null, null, app.IsSubscribed(channelId), false);
        // "Most viewed" (in the design) needs view counts, which the core doesn't have yet.
        Filters = new ChipGroup(["Latest", "Unwatched"]);
        Filters.Changed += _ => ApplyFilter();
        WeakReferenceMessenger.Default.Register<SubscriptionsChangedMessage>(this);
    }

    public string ChannelId { get; }

    [ObservableProperty] public partial Channel Channel { get; set; }

    [ObservableProperty] public partial bool IsLoadingMore { get; set; }

    public ChipGroup Filters { get; }

    public string Title => Channel.Title;

    public string Initial => VideoText.Initial(Channel.Title);

    public bool HasAvatar => !string.IsNullOrEmpty(Channel.AvatarUrl);

    public string AvatarUrl => Channel.AvatarUrl ?? "";

    /// <summary>"184K subscribers · 312 videos · since 2017".</summary>
    public string Facts => string.Join(" · ", new[] { Channel.Handle, VideoText.ChannelFacts(Channel) }.Where(s => !string.IsNullOrEmpty(s)));

    public string? Description => Channel.Description;

    public bool HasDescription => !string.IsNullOrWhiteSpace(Channel.Description);

    public bool IsSubscribed => Channel.Subscribed;

    public string SubscribeLabel => IsSubscribed ? "Subscribed" : "Subscribe";

    public bool LowEffort => Channel.LowEffort;

    public bool HasMore => _continuation is not null;

    public override string EmptyGlyph => Failure is null ? "\uE714" : "\uE7BA";

    public override string EmptyTitle => Failure is not null ? "Couldn't load" : Filters.SelectedIndex == 1 && _all.Count > 0 ? "All caught up" : "No videos";

    public override string EmptyMessage => Failure ?? (Filters.SelectedIndex == 1 && _all.Count > 0 ? "You've watched everything loaded so far." : "This channel has no videos (Shorts are left out).");

    partial void OnChannelChanged(Channel value) => OnPropertyChanged(string.Empty);

    [RelayCommand]
    public async Task LoadAsync()
    {
        IsLoading = true;
        try
        {
            var page = await App.Run(c => c.Channel(ChannelId));
            Channel = page.Channel;
            _all.Clear();
            _all.AddRange(page.Videos);
            _continuation = page.Continuation;
            Failure = null;
        }
        catch (Exception e)
        {
            Failure = VideoText.Describe(e);
        }
        finally
        {
            IsLoading = false;
        }
        ApplyFilter();
    }

    /// <summary>The next page of videos (scrolled near the end).</summary>
    [RelayCommand]
    public async Task LoadMoreAsync()
    {
        if (_continuation is not { } continuation || IsLoadingMore || IsLoading)
        {
            return;
        }
        IsLoadingMore = true;
        try
        {
            var title = Channel.Title;
            var more = await App.Run(c => c.ChannelVideos(ChannelId, title, continuation));
            var known = _all.Select(v => v.Id).ToHashSet();
            _all.AddRange(more.Videos.Where(v => known.Add(v.Id)));
            _continuation = more.Continuation;
        }
        catch (Exception e)
        {
            App.Report(e);
        }
        finally
        {
            IsLoadingMore = false;
        }
        ApplyFilter();
        OnPropertyChanged(nameof(HasMore));
    }

    [RelayCommand]
    private Task ToggleSubscribe() => App.SetSubscribedAsync(Channel, !IsSubscribed);

    [RelayCommand]
    private Task OpenInBrowser() => AppServices.Host.LaunchAsync(VideoText.ChannelUrl(ChannelId));

    private void ApplyFilter()
    {
        SetVideos(Filters.SelectedIndex == 1 ? _all.Where(v => !v.Watched).ToList() : _all);
        OnPropertyChanged(nameof(EmptyTitle));
        OnPropertyChanged(nameof(EmptyMessage));
        OnPropertyChanged(nameof(HasMore));
    }

    protected override async Task OnListsChangedAsync()
    {
        if (_all.Count == 0)
        {
            return;
        }
        try
        {
            var ids = _all.Select(v => v.Id).ToArray();
            var byId = (await App.Run(c => c.VideosById(ids))).GroupBy(v => v.Id).ToDictionary(g => g.Key, g => g.First());
            for (var i = 0; i < _all.Count; i++)
            {
                _all[i] = byId.GetValueOrDefault(_all[i].Id) ?? _all[i];
            }
            ApplyFilter();
        }
        catch (Exception e)
        {
            System.Diagnostics.Debug.WriteLine($"refreshing a channel: {VideoText.Describe(e)}");
        }
    }

    public void Receive(SubscriptionsChangedMessage message)
    {
        if (message.ChannelId == ChannelId)
        {
            Channel = Channel with { Subscribed = message.Subscribed };
        }
    }
}
