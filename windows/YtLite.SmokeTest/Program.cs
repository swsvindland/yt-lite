// Calls the Rust core through the generated bindings, in a throwaway data
// folder, without touching the sign-in in the OS credential store.
//   dotnet run --project windows/YtLite.SmokeTest              offline checks
//   dotnet run --project windows/YtLite.SmokeTest -- --network  also Search, a channel, and resolving a stream
using System.Diagnostics;
using YtLite;
using YtLite.Interop;
using YtLite.ViewModels;

var network = args.Contains("--network");
var root = Path.Combine(Path.GetTempPath(), $"yt-lite-smoke-{Environment.ProcessId}");
var failures = 0;

void Check(string what, Func<object?> test)
{
    var clock = Stopwatch.StartNew();
    try
    {
        var result = test();
        Console.WriteLine($"ok    {what} ({clock.ElapsedMilliseconds} ms){(result is null ? "" : $": {result}")}");
    }
    catch (Exception e)
    {
        failures++;
        Console.WriteLine($"FAIL  {what}: {e.GetType().Name}: {VideoText.Describe(e)}");
    }
}

try
{
    Check("credential_store_name", () => YtLiteFfiMethods.CredentialStoreName());
    Check("init_logging", () =>
    {
        YtLiteFfiMethods.InitLogging(Path.Combine(root, "logs", "yt-lite.log"), true);
        return null;
    });

    using var core = new YtLiteCore(root, "", "");
    Check("new YtLiteCore", () => root);
    Check("has_google_client is false without one", () =>
        core.HasGoogleClient() ? throw new Exception("expected no client") : (object?)null);
    Check("explore_topics", () => string.Join(", ", core.ExploreTopics()));
    Check("videos(Subscriptions) on an empty cache", () => core.Videos(Feed.Subscriptions, false).Length);
    Check("history", () => core.History().Length);
    Check("downloads_dir", () => core.DownloadsDir());
    Check("offline_storage", () =>
    {
        var s = core.OfflineStorage();
        return $"saved {s.SavedBytes} B, smart {s.SmartBytes} B, free {(s.FreeBytes is ulong f ? VideoText.Bytes(f) : "?")}";
    });

    Check("subscribe, subscriptions, unsubscribe", () =>
    {
        var channel = new Channel("UCYO_jab_esuFRV4b17AJtAw", "3Blue1Brown", "@3blue1brown", null, null, null, null, null, false, false);
        core.Subscribe(channel);
        var list = core.Subscriptions();
        if (list.Length != 1 || list[0].Id != channel.Id || !list[0].Subscribed)
        {
            throw new Exception($"got {list.Length} subscriptions");
        }
        core.Unsubscribe(channel.Id);
        return core.Subscriptions().Length == 0 ? "round trip" : throw new Exception("still subscribed");
    });

    Check("errors arrive as FfiException.Failed", () =>
    {
        try
        {
            core.StartSignIn(null);
        }
        catch (FfiException.Failed e)
        {
            return e.reason;
        }
        throw new Exception("start_sign_in without a client should fail");
    });

    Check("cancel token", () =>
    {
        using var token = new CancelToken();
        token.Cancel();
        return token.IsCancelled() ? "cancelled" : throw new Exception("not cancelled");
    });

    Check("download listener is called back from Rust", () =>
    {
        var listener = new Listener();
        core.SetDownloadListener(listener);
        core.Download("dQw4w9WgXcQ", 720, false);
        if (!listener.Called.Wait(TimeSpan.FromSeconds(5)))
        {
            throw new Exception("no callback");
        }
        // (Downloads() lists only videos already in the cache; this one isn't.)
        var waiting = core.DownloadsWaiting();
        core.RemoveDownload("dQw4w9WgXcQ");
        return waiting == 1 && core.DownloadsWaiting() == 0
            ? $"progressOnly={listener.ProgressOnly}, queued then removed"
            : throw new Exception($"waiting {waiting}, then {core.DownloadsWaiting()}");
    });

    Check("CoreService starts in a folder", () =>
    {
        using var service = CoreService.Start(new AppPaths(Path.Combine(root, "service")));
        return service.Core is null ? throw new Exception(service.StartupError) : $"settings at {service.Paths.SettingsFile}";
    });

    Check("settings round-trip through JSON", () =>
    {
        var file = Path.Combine(root, "settings-test.json");
        var settings = AppSettings.Load(file);
        settings.MaxHeight = 1440;
        settings.HideLowEffort = false;
        settings.Window = new WindowPlacement(10, 20, 1300, 800, true);
        var back = AppSettings.Load(file);
        return back is { MaxHeight: 1440, HideLowEffort: false, Window: { Width: 1300, Maximized: true } }
            ? "saved on change, read back"
            : throw new Exception(File.ReadAllText(file));
    });

    Check("VideoStats: a live stream's count is people watching", () =>
    {
        var info = new VideoInfo(Views: 3400, Likes: null, Dislikes: null, DateText: null, Description: []);
        var live = VideoStats.From(info, live: true);
        var recorded = VideoStats.From(info, live: false);
        if (live.ViewsCaption != "watching" || recorded.ViewsCaption != "views")
        {
            throw new Exception($"{live.ViewsCaption} / {recorded.ViewsCaption}");
        }
        return $"{live.ViewsText} {live.ViewsCaption}";
    });
    Check("VideoText", () =>
    {
        var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var v = new Video("abc", "t", "Bench Notes", "UC1", now - 3 * 86_400, 2292, false, false, 0.34, null, Offline.No);
        var resume = VideoText.ResumeSeconds(v) ?? throw new Exception("no resume point");
        return $"{VideoText.Duration(v)}, {VideoText.Age(v)}, resume at {VideoText.Clock(resume)}, {VideoText.Compact(184_000)}, {VideoText.Compact(1_234_567)}";
    });

    if (network)
    {
        Video[] found = [];
        Check("search (network)", () =>
        {
            found = core.Search("synthesizer repair");
            return $"{found.Length} videos, first: {found.FirstOrDefault()?.Title}";
        });
        Check("search_channels (network)", () => core.SearchChannels("3blue1brown").FirstOrDefault()?.Title);
        Check("channel page (network)", () =>
        {
            var page = core.Channel("UCYO_jab_esuFRV4b17AJtAw");
            return $"{page.Channel.Title}: {VideoText.ChannelFacts(page.Channel)}; {page.Videos.Length} videos, more: {page.Continuation is not null}";
        });
        Check("video_info (network)", () =>
        {
            var info = core.VideoInfo("jNQXAC9IVRw");
            if (info.Views is not > 400_000_000)
            {
                throw new Exception($"views: {info.Views}");
            }
            var seeks = info.Description.Count(p => p.Link is DescriptionLink.Seek);
            return $"{VideoText.Compact(info.Views.Value)} views, {info.Likes} likes, ~{info.Dislikes} dislikes, {info.DateText}, {seeks} timestamps";
        });
        Check("play resolves an HLS stream (network)", () =>
        {
            var id = found.FirstOrDefault(v => !v.Live)?.Id ?? "dQw4w9WgXcQ";
            var p = core.Play(id, 1080, false, false);
            core.SaveProgress(id, 42, 300);
            var resumed = core.Play(id, 1080, false, false).StartSecs;
            return $"{p.Title}: {new Uri(p.Url).Host}, live={p.IsLive}, resumes at {resumed}s";
        });
        Check("details view model: stats, description, a timestamp plays from there (network)", () =>
        {
            using var service = CoreService.Start(new AppPaths(Path.Combine(root, "details")));
            var host = new FakeHost();
            AppServices.Initialize(service, host);
            var zoo = new Video(
                Id: "jNQXAC9IVRw", Title: "Me at the zoo", Channel: "jawed", ChannelId: "UC4QobU6STFB0P71PMvOGN5A",
                Published: 1_114_300_800, DurationSecs: 19, Live: false, Watched: false, Progress: null,
                LastPlayed: null, Offline: Offline.No);
            var details = new VideoDetailsViewModel(service) { DebounceSelection = true };
            details.Video = zoo;
            var waited = System.Diagnostics.Stopwatch.StartNew();
            while (details.InfoState == DetailsState.Loading && waited.Elapsed < TimeSpan.FromSeconds(15))
            {
                Thread.Sleep(50);
            }
            if (details.InfoState != DetailsState.Loaded)
            {
                throw new Exception($"details: {details.InfoState}");
            }
            if (details.Stats.Views is not > 400_000_000 || !details.HasDescription)
            {
                throw new Exception($"views {details.Stats.Views}, {details.DescriptionParts.Count} parts");
            }
            var at = details.DescriptionParts.Select(p => p.Link).OfType<DescriptionLink.Seek>().First(s => s.Secs == 5);
            details.SeekAsync(at.Secs).GetAwaiter().GetResult();
            var opened = host.Opened ?? throw new Exception(AppServices.Watch.Failure ?? "the player wasn't opened");
            if (opened.StartSecs != 5)
            {
                throw new Exception($"started at {opened.StartSecs}s");
            }
            return $"{details.Stats.ViewsText} views, {details.Stats.DislikesText} dislikes, {details.DateText}, " +
                $"{details.DescriptionParts.Count} parts; 0:05 plays from {opened.StartSecs}s";
        });
        Check("view models: search, details, play, history (network)", () =>
        {
            using var service = CoreService.Start(new AppPaths(Path.Combine(root, "vm")));
            var host = new FakeHost();
            AppServices.Initialize(service, host);
            var search = new SearchViewModel(service) { Query = "synthesizer repair" };
            search.SearchAsync().GetAwaiter().GetResult();
            if (search.Items.Count == 0)
            {
                throw new Exception(search.Failure ?? "no results");
            }
            search.Selected = search.Items.First(i => !i.Video.Live);
            var details = search.Details;
            AppServices.Watch.PlayAsync(details.Video!, null, false, details.UpNext).GetAwaiter().GetResult();
            var opened = host.Opened ?? throw new Exception(AppServices.Watch.Failure ?? "the player wasn't opened");
            var history = new HistoryViewModel(service);
            history.AppearedAsync().GetAwaiter().GetResult();
            var top = history.Items.FirstOrDefault() ?? throw new Exception("History is empty after playing");
            return $"{search.Items.Count} cards; \"{details.PlayLabel}\" · {details.ChannelLine}; " +
                $"opened {new Uri(opened.Url).Host}, {AppServices.Watch.UpNext.Count} up next, watch page shown: {host.ShowedWatch}; " +
                $"History: {top.Title} ({top.Meta})";
        });
    }
}
finally
{
    try
    {
        Directory.Delete(root, recursive: true);
    }
    catch (IOException)
    {
    }
}

Console.WriteLine(failures == 0 ? "all passed" : $"{failures} failed");
return failures == 0 ? 0 : 1;

/// <summary>Stands in for the WinUI app: records what the view models ask for.</summary>
sealed class FakeHost : IAppHost, IVideoPlayer
{
    public Playable? Opened { get; private set; }

    public bool ShowedWatch { get; private set; }

    public IVideoPlayer Player => this;

    public void CopyText(string text) { }

    public Task LaunchAsync(string target) => Task.CompletedTask;

    public void ShowWatch() => ShowedWatch = true;

    public void ShowChannel(string channelId, string title) { }

    public void Open(Playable playable, Video video) => Opened = playable;

    public void TogglePlayPause() { }

    public bool SeekTo(double secs) => false;

    public void Stop() => Opened = null;
}

sealed class Listener : DownloadListener
{
    public ManualResetEventSlim Called { get; } = new();

    public bool? ProgressOnly { get; private set; }

    public void DownloadsChanged(bool progressOnly)
    {
        ProgressOnly = progressOnly;
        Called.Set();
    }
}
