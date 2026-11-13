using YtLite.ViewModels;

namespace YtLite;

/// <summary>The app-wide services, set up once in <c>App.OnLaunched</c>.</summary>
public static class AppServices
{
    public static CoreService Core { get; private set; } = null!;

    public static IAppHost Host { get; private set; } = null!;

    /// <summary>The Watch page and the player (there is one of each).</summary>
    public static WatchViewModel Watch { get; private set; } = null!;

    public static void Initialize(CoreService core, IAppHost host)
    {
        Core = core;
        Host = host;
        Watch = new WatchViewModel(core, host);
    }

    /// <summary>Google sign-in in the default browser.</summary>
    public static Task SignInAsync() => Core.SignInAsync(Host.LaunchAsync);
}
