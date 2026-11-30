using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite;

/// <summary>
/// Owns the Rust core (<see cref="YtLiteCore"/>). Every core call blocks
/// (network or SQLite), so each runs on the thread pool via <see cref="Run{T}"/>;
/// awaiting it from the UI thread comes back to the UI thread. Messages go
/// out on the UI thread (the one that created this).
/// </summary>
public sealed partial class CoreService : ObservableObject, IDisposable
{
    private readonly SynchronizationContext? _ui;
    private readonly Lock _runLock = new();
    private Task? _downloads;
    private CancelToken? _downloadsCancel;
    private bool _runAgain;
    private bool _runAgainSmart;
    private Timer? _smartTimer;
    private Timer? _retryTimer;
    private SignIn? _pendingSignIn;
    private Dictionary<string, Channel> _subscribed = new();

    private CoreService(AppPaths paths, AppSettings settings)
    {
        _ui = SynchronizationContext.Current;
        Paths = paths;
        Settings = settings;
    }

    public AppPaths Paths { get; }

    public AppSettings Settings { get; }

    /// <summary><c>null</c> if the core didn't start (see <see cref="StartupError"/>).</summary>
    public YtLiteCore? Core { get; private set; }

    public string? StartupError { get; private set; }

    public bool HasGoogleClient { get; private set; }

    [ObservableProperty] public partial bool SignedIn { get; set; }

    [ObservableProperty] public partial bool SigningIn { get; set; }

    /// <summary>Set if Windows Credential Manager can't keep the sign-in.</summary>
    [ObservableProperty] public partial string? CredentialProblem { get; set; }

    /// <summary>The latest error worth showing (the shell's InfoBar).</summary>
    [ObservableProperty] public partial string? ErrorMessage { get; set; }

    /// <summary>
    /// Starts the core in <paramref name="paths"/>. Never throws: a failure
    /// leaves <see cref="Core"/> null and says why in <see cref="StartupError"/>.
    /// </summary>
    public static CoreService Start(AppPaths paths, string clientId = "", string clientSecret = "", bool verboseLog = false)
    {
        var settings = AppSettings.Load(paths.SettingsFile);
        var service = new CoreService(paths, settings);
        try
        {
            paths.AdoptLegacyConfig();
            try
            {
                YtLiteFfiMethods.InitLogging(paths.LogFile, verboseLog);
            }
            catch (FfiException)
            {
                // No log file is no reason not to start.
            }
            var core = new YtLiteCore(paths.Root, clientId, clientSecret);
            core.SetHideLowEffort(settings.HideLowEffort);
            core.SetDownloadListener(new Listener(service));
            service.Core = core;
            service.HasGoogleClient = core.HasGoogleClient();
        }
        catch (Exception e) when (e is FfiException or DllNotFoundException or EntryPointNotFoundException or BadImageFormatException or UniffiException)
        {
            service.StartupError = $"yt-lite couldn't start: {VideoText.Describe(e)}";
        }
        settings.PropertyChanged += service.OnSettingChanged;
        return service;
    }

    /// <summary>Background work after the window is up: sign-in state, subscriptions, downloads.</summary>
    public async Task StartBackgroundAsync()
    {
        if (Core is null)
        {
            ErrorMessage = StartupError;
            return;
        }
        await CheckSignInAsync();
        await ReloadSubscribedAsync();
        if (await Run(c => c.DownloadsWaiting()) > 0)
        {
            RunDownloads();
        }
        // Smart downloads: shortly after start, then every six hours.
        _smartTimer = new Timer(_ => Post(() => { if (Settings.SmartDownloads) RunDownloads(smart: true); }),
            null, TimeSpan.FromMinutes(2), TimeSpan.FromHours(6));
    }

    /// <summary>Runs blocking core work on the thread pool.</summary>
    public Task<T> Run<T>(Func<YtLiteCore, T> work)
    {
        var core = Core ?? throw new FfiException.Failed(StartupError ?? "yt-lite didn't start");
        return Task.Run(() => work(core));
    }

    public Task Run(Action<YtLiteCore> work) => Run(c =>
    {
        work(c);
        return true;
    });

    /// <summary>Shows <paramref name="e"/> in the shell, unless it's a cancelled sign-in.</summary>
    public void Report(Exception e)
    {
        if (!VideoText.IsCancelled(e))
        {
            ErrorMessage = VideoText.Describe(e);
        }
    }

    // Sign-in

    public async Task CheckSignInAsync()
    {
        if (Core is null || SigningIn)
        {
            return;
        }
        try
        {
            SignedIn = await Run(c => c.IsSignedIn());
            CredentialProblem = await Run(c => c.CredentialStoreProblem());
        }
        catch (Exception e)
        {
            Report(e);
        }
    }

    /// <summary>
    /// Google sign-in through the default browser: the core listens on
    /// 127.0.0.1 for the redirect. <paramref name="openBrowser"/> shows the
    /// consent page. <see cref="CancelSignIn"/> stops waiting.
    /// </summary>
    public async Task SignInAsync(Func<string, Task> openBrowser)
    {
        if (Core is null || SigningIn)
        {
            return;
        }
        if (CredentialProblem is { } problem)
        {
            ErrorMessage = $"Can't save the sign-in: {problem}";
            return;
        }
        SigningIn = true;
        try
        {
            var pending = await Run(c => c.StartSignIn(null));
            _pendingSignIn = pending;
            await openBrowser(pending.Url());
            await Run(c => c.FinishSignIn(pending));
            SignedIn = true;
            WeakReferenceMessenger.Default.Send(new SignedInMessage(true));
        }
        catch (Exception e)
        {
            Report(e);
        }
        finally
        {
            SigningIn = false;
            _pendingSignIn?.Dispose();
            _pendingSignIn = null;
        }
    }

    public void CancelSignIn() => _pendingSignIn?.Cancel();

    public async Task SignOutAsync()
    {
        try
        {
            await Run(c => c.SignOut());
        }
        catch (Exception e)
        {
            Report(e);
        }
        SignedIn = false;
        WeakReferenceMessenger.Default.Send(new SignedInMessage(false));
    }

    // Videos

    public Task<Video[]> VideosAsync(Feed feed) => Run(c => c.Videos(feed, Settings.HideWatched));

    /// <summary>Views, likes, estimated dislikes, the date and the description (kept 10 minutes by the core).</summary>
    public Task<VideoInfo> VideoInfoAsync(string id) => Run(c => c.VideoInfo(id));

    /// <summary>Fetches a feed from YouTube into the cache. Not signed in is not an error here.</summary>
    public async Task RefreshAsync(Feed feed)
    {
        try
        {
            await Run(c => c.Refresh(feed));
        }
        catch (FfiException.NotSignedIn)
        {
        }
        if (feed == Feed.Subscriptions)
        {
            await ReloadSubscribedAsync();
        }
    }

    public async Task SetWatchedAsync(Video v, bool watched)
    {
        try
        {
            await Run(c => c.SetWatched(v.Id, watched));
        }
        catch (Exception e)
        {
            Report(e);
        }
        ListsChanged();
    }

    /// <summary>A resume point, or watched once it's finished. <paramref name="refresh"/>: lists catch up.</summary>
    public async Task SaveProgressAsync(string videoId, double position, double? duration, bool refresh)
    {
        try
        {
            await Run(c => c.SaveProgress(videoId, position, duration));
        }
        catch (Exception e)
        {
            // Losing a resume point isn't worth an alert.
            System.Diagnostics.Debug.WriteLine($"save_progress {videoId}: {VideoText.Describe(e)}");
        }
        if (refresh)
        {
            ListsChanged();
        }
    }

    public async Task RemoveFromHistoryAsync(Video v)
    {
        try
        {
            await Run(c => c.RemoveFromHistory(v.Id));
        }
        catch (Exception e)
        {
            Report(e);
        }
        ListsChanged();
    }

    public async Task ClearHistoryAsync()
    {
        try
        {
            await Run(c => c.ClearHistory());
        }
        catch (Exception e)
        {
            Report(e);
        }
        ListsChanged();
    }

    /// <summary>Tells every list to re-read watched state and progress.</summary>
    public void ListsChanged() => Post(() => WeakReferenceMessenger.Default.Send(new ListsChangedMessage()));

    // Channels

    public bool IsSubscribed(string channelId) => _subscribed.ContainsKey(channelId);

    /// <summary>What's known about a channel you subscribe to (its subscriber count, say).</summary>
    public Channel? SubscribedChannel(string channelId) => _subscribed.GetValueOrDefault(channelId);

    public async Task ReloadSubscribedAsync()
    {
        try
        {
            var list = await Run(c => c.Subscriptions());
            _subscribed = list.ToDictionary(c => c.Id);
        }
        catch (Exception e)
        {
            System.Diagnostics.Debug.WriteLine($"subscriptions: {VideoText.Describe(e)}");
        }
    }

    /// <summary>Subscribes or unsubscribes in yt-lite (never on your YouTube account).</summary>
    public async Task SetSubscribedAsync(Channel channel, bool subscribed)
    {
        try
        {
            await Run(c =>
            {
                if (subscribed)
                {
                    c.Subscribe(channel);
                }
                else
                {
                    c.Unsubscribe(channel.Id);
                }
            });
        }
        catch (Exception e)
        {
            Report(e);
            return;
        }
        await ReloadSubscribedAsync();
        WeakReferenceMessenger.Default.Send(new SubscriptionsChangedMessage(channel.Id, subscribed));
    }

    /// <summary>A channel record from what a video says about it (to subscribe from the Watch page).</summary>
    public Channel ChannelOf(Video v) =>
        SubscribedChannel(v.ChannelId) ?? new Channel(v.ChannelId, v.Channel, null, null, null, null, null, null, false, false);

    // Downloads

    public async Task DownloadAsync(Video v, bool audioOnly)
    {
        try
        {
            await Run(c => c.Download(v.Id, (uint)Settings.DownloadQuality, audioOnly));
        }
        catch (Exception e)
        {
            Report(e);
            return;
        }
        RunDownloads();
    }

    public async Task RemoveDownloadAsync(string videoId)
    {
        try
        {
            await Run(c => c.RemoveDownload(videoId));
        }
        catch (Exception e)
        {
            Report(e);
        }
    }

    /// <summary>
    /// Downloads what was asked for (and, with <paramref name="smart"/>, fills
    /// smart downloads) on a background thread. One run at a time; asking
    /// during a run runs once more afterwards.
    /// </summary>
    public void RunDownloads(bool smart = false)
    {
        if (Core is null)
        {
            return;
        }
        lock (_runLock)
        {
            if (_downloads is { IsCompleted: false })
            {
                _runAgain = true;
                _runAgainSmart |= smart;
                return;
            }
            var cancel = new CancelToken();
            _downloadsCancel = cancel;
            _downloads = Task.Run(() => DownloadLoop(Core, smart, cancel));
        }
    }

    private void DownloadLoop(YtLiteCore core, bool smart, CancelToken cancel)
    {
        while (true)
        {
            var policy = smart && Settings.SmartDownloads
                ? new SmartDownloads((ulong)Settings.SmartGigabytes * 1_000_000_000UL, (uint)Settings.DownloadQuality, false)
                : null;
            RunResult result;
            try
            {
                result = core.RunDownloads(policy, cancel);
            }
            catch (Exception e)
            {
                Post(() => Report(e));
                return;
            }
            lock (_runLock)
            {
                if (cancel.IsCancelled())
                {
                    return;
                }
                if (!_runAgain)
                {
                    if (result.Outcome == RunOutcome.Offline)
                    {
                        // Try again once the connection is back.
                        _retryTimer?.Dispose();
                        _retryTimer = new Timer(_ => RunDownloads(), null, TimeSpan.FromMinutes(5), Timeout.InfiniteTimeSpan);
                    }
                    return;
                }
                _runAgain = false;
                smart = _runAgainSmart;
                _runAgainSmart = false;
            }
        }
    }

    private void OnSettingChanged(object? sender, System.ComponentModel.PropertyChangedEventArgs e)
    {
        switch (e.PropertyName)
        {
            case nameof(AppSettings.HideLowEffort):
                Core?.SetHideLowEffort(Settings.HideLowEffort);
                ListsChanged();
                break;
            case nameof(AppSettings.HideWatched):
                ListsChanged();
                break;
            case nameof(AppSettings.SmartDownloads) when Settings.SmartDownloads:
                RunDownloads(smart: true);
                break;
            case nameof(AppSettings.SmartDownloads):
                _ = Run(c => c.ClearSmartDownloads()).ContinueWith(t => { if (t.Exception is { } x) Post(() => Report(x)); },
                    TaskScheduler.Default);
                break;
        }
    }

    private void OnDownloadsChanged(bool progressOnly) => Post(() =>
    {
        WeakReferenceMessenger.Default.Send(new DownloadsChangedMessage(progressOnly));
        if (!progressOnly)
        {
            // Offline badges on the lists.
            WeakReferenceMessenger.Default.Send(new ListsChangedMessage());
        }
    });

    private void Post(Action action)
    {
        if (_ui is null || SynchronizationContext.Current == _ui)
        {
            action();
        }
        else
        {
            _ui.Post(_ => action(), null);
        }
    }

    public void Dispose()
    {
        _smartTimer?.Dispose();
        _retryTimer?.Dispose();
        _downloadsCancel?.Cancel();
        _pendingSignIn?.Cancel();
        Settings.Save();
    }

    /// <summary>Called by the core on its download thread.</summary>
    private sealed class Listener(CoreService owner) : DownloadListener
    {
        public void DownloadsChanged(bool progressOnly) => owner.OnDownloadsChanged(progressOnly);
    }
}
