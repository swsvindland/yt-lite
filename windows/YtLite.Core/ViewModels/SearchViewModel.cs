using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;

namespace YtLite.ViewModels;

/// <summary>Videos (never Shorts) or channels.</summary>
public sealed partial class SearchViewModel : VideoListViewModel, IRecipient<SubscriptionsChangedMessage>
{
    private const int VideosScope = 0;
    private const int ChannelsScope = 1;

    /// <summary>The query each scope's results are for.</summary>
    private readonly Dictionary<int, string> _searched = [];

    public SearchViewModel(CoreService app) : base(app)
    {
        Scope = new ChipGroup(["Videos", "Channels"]);
        Scope.Changed += OnScopeChanged;
        WeakReferenceMessenger.Default.Register<SubscriptionsChangedMessage>(this);
    }

    [ObservableProperty] public partial string Query { get; set; } = "";

    public ChipGroup Scope { get; }

    public ObservableCollection<ChannelItem> Channels { get; } = [];

    public bool IsVideos => Scope.SelectedIndex == VideosScope;

    public bool IsChannels => Scope.SelectedIndex == ChannelsScope;

    public bool ShowChannelsEmpty => IsChannels && Channels.Count == 0 && !IsLoading;

    public bool ShowVideosEmpty => IsVideos && ShowEmpty;

    public override string EmptyGlyph => Failure is null ? "\uE721" : "\uE7BA"; // Search, Warning

    public override string EmptyTitle => (Failure, IsVideos, _searched.ContainsKey(Scope.SelectedIndex)) switch
    {
        (not null, _, _) => "Search failed",
        (_, true, true) => "No results",
        (_, true, false) => "Search YouTube",
        (_, false, true) => "No channels found",
        _ => "Find channels",
    };

    public override string EmptyMessage => Failure ?? (IsVideos
        ? "Results never include Shorts."
        : "Open a channel to see its videos and subscribe.");

    [RelayCommand]
    public async Task SearchAsync()
    {
        var q = Query.Trim();
        if (q.Length == 0)
        {
            return;
        }
        var scope = Scope.SelectedIndex;
        IsLoading = true;
        NotifyEmpty();
        try
        {
            if (scope == VideosScope)
            {
                Selected = null;
                SetVideos(await App.Run(c => c.Search(q)));
            }
            else
            {
                var found = await App.Run(c => c.SearchChannels(q));
                Channels.Clear();
                foreach (var c in found)
                {
                    Channels.Add(new ChannelItem(c));
                }
            }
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
        _searched[scope] = q;
        NotifyEmpty();
    }

    [RelayCommand]
    private void OpenChannel(ChannelItem? item)
    {
        if (item is not null)
        {
            AppServices.Host.ShowChannel(item.Id, item.Title);
        }
    }

    private void OnScopeChanged(int scope)
    {
        Failure = null;
        OnPropertyChanged(nameof(IsVideos));
        OnPropertyChanged(nameof(IsChannels));
        NotifyEmpty();
        var q = Query.Trim();
        if (q.Length > 0 && _searched.GetValueOrDefault(scope) != q)
        {
            _ = SearchAsync();
        }
    }

    private void NotifyEmpty()
    {
        OnPropertyChanged(nameof(ShowChannelsEmpty));
        OnPropertyChanged(nameof(ShowVideosEmpty));
        OnPropertyChanged(nameof(EmptyTitle));
        OnPropertyChanged(nameof(EmptyMessage));
        OnPropertyChanged(nameof(EmptyGlyph));
    }

    /// <summary>Subscribed from a channel's page: update the checkmarks.</summary>
    public void Receive(SubscriptionsChangedMessage message)
    {
        foreach (var item in Channels.Where(c => c.Id == message.ChannelId))
        {
            item.Channel = item.Channel with { Subscribed = message.Subscribed };
        }
    }
}
