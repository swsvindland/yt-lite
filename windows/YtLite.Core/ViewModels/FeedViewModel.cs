using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>Subscriptions or For you: the cached list first, then a refresh from YouTube.</summary>
public sealed partial class FeedViewModel : VideoListViewModel,
    IRecipient<SignedInMessage>, IRecipient<SubscriptionsChangedMessage>
{
    private static readonly TimeSpan RefreshEvery = TimeSpan.FromMinutes(15);

    private Video[] _all = [];
    private DateTimeOffset? _lastRefresh;
    /// <summary>Subscribed to a channel since: fetch its uploads when this shows again.</summary>
    private bool _needsRefresh;
    private bool _autoRefreshing;

    public FeedViewModel(CoreService app, Feed feed) : base(app)
    {
        Feed = feed;
        Filters = new ChipGroup(["All", "Unwatched", "In progress"]);
        Filters.Changed += _ => ApplyFilter();
        WeakReferenceMessenger.Default.Register<SignedInMessage>(this);
        WeakReferenceMessenger.Default.Register<SubscriptionsChangedMessage>(this);
        App.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(CoreService.SignedIn) or nameof(CoreService.SigningIn))
            {
                OnPropertyChanged(nameof(ShowSignIn));
                OnPropertyChanged(nameof(CanSignIn));
                OnPropertyChanged(nameof(EmptyMessage));
            }
        };
    }

    public Feed Feed { get; }

    public string Title => Feed == Feed.Subscriptions ? "Subscriptions" : "For you";

    public bool IsSubscriptions => Feed == Feed.Subscriptions;

    public ChipGroup Filters { get; }

    /// <summary>The empty Subscriptions list offers to sign in.</summary>
    public bool ShowSignIn => IsSubscriptions && !App.SignedIn && App.HasGoogleClient;

    public bool CanSignIn => !App.SigningIn;

    public override string EmptyGlyph => Failure is not null ? "\uE7BA" : IsSubscriptions ? "\uE716" : "\uE734";

    public override string EmptyTitle => (Failure, Feed, Filters.SelectedIndex, _all.Length) switch
    {
        (not null, _, _, _) => "Couldn't load",
        (_, _, 1, > 0) => "All caught up",
        (_, _, 2, > 0) => "Nothing in progress",
        (_, Feed.Subscriptions, _, _) when !App.SignedIn => "No subscriptions yet",
        (_, Feed.ForYou, _, _) => "Nothing here yet",
        _ => "No videos yet",
    };

    public override string EmptyMessage => (Failure, Feed, Filters.SelectedIndex, _all.Length) switch
    {
        (not null, _, _, _) => Failure,
        (_, _, 1, > 0) => "You've watched everything here.",
        (_, _, 2, > 0) => "Videos you stop partway show up here.",
        (_, Feed.Subscriptions, _, _) when !App.SignedIn =>
            "Sign in to bring over the channels you subscribe to on YouTube, or find channels in Search and subscribe right here.",
        (_, Feed.ForYou, _, _) => "Watch a few videos and yt-lite will recommend more like them.",
        _ => "Refresh to check for new uploads.",
    };

    /// <summary>Each time the page shows: the cache, then a refresh if it's stale.</summary>
    public async Task AppearedAsync()
    {
        if (_all.Length == 0)
        {
            await ReloadAsync();
        }
        if (_needsRefresh || _lastRefresh is not { } last || DateTimeOffset.UtcNow - last > RefreshEvery)
        {
            await RefreshAsync();
        }
    }

    /// <summary>Keeps Subscriptions fresh while the app runs (call once, on the UI thread).</summary>
    public async void StartAutoRefresh()
    {
        if (_autoRefreshing)
        {
            return;
        }
        _autoRefreshing = true;
        using var timer = new PeriodicTimer(RefreshEvery);
        while (await timer.WaitForNextTickAsync())
        {
            if (!IsLoading)
            {
                await RefreshAsync();
            }
        }
    }

    [RelayCommand]
    public async Task RefreshAsync()
    {
        if (IsLoading)
        {
            return;
        }
        IsLoading = true;
        _needsRefresh = false;
        try
        {
            await App.RefreshAsync(Feed);
            Failure = null;
            _lastRefresh = DateTimeOffset.UtcNow;
        }
        catch (Exception e)
        {
            Failure = VideoText.Describe(e);
        }
        finally
        {
            IsLoading = false;
        }
        await ReloadAsync();
    }

    [RelayCommand]
    private Task SignIn() => AppServices.SignInAsync();

    private async Task ReloadAsync()
    {
        try
        {
            _all = await App.VideosAsync(Feed);
        }
        catch (Exception e)
        {
            Failure = VideoText.Describe(e);
        }
        ApplyFilter();
    }

    private void ApplyFilter()
    {
        IEnumerable<Video> shown = Filters.SelectedIndex switch
        {
            1 => _all.Where(v => !v.Watched),
            2 => _all.Where(v => !v.Watched && v.Progress is > 0),
            _ => _all,
        };
        SetVideos(shown.ToList());
        OnPropertyChanged(nameof(EmptyTitle));
        OnPropertyChanged(nameof(EmptyMessage));
        OnPropertyChanged(nameof(EmptyGlyph));
    }

    // "Hide watched" can change which videos are in the list, not just how they look.
    protected override Task OnListsChangedAsync() => ReloadAsync();

    public void Receive(SignedInMessage message)
    {
        if (message.SignedIn && IsSubscriptions)
        {
            _ = RefreshAsync();
        }
    }

    public void Receive(SubscriptionsChangedMessage message)
    {
        if (IsSubscriptions)
        {
            _needsRefresh = message.Subscribed;
            _ = ReloadAsync();
        }
    }
}
