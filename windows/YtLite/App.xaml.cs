using Microsoft.UI.Xaml;
using YtLite.Playback;

namespace YtLite;

public partial class App : Application
{
    private MainWindow? _window;
    private CoreService? _core;

    public App()
    {
        InitializeComponent();
        Instance = this;
        UnhandledException += (_, e) =>
        {
            // Keep going and say what happened, rather than vanish.
            e.Handled = true;
            _core?.Report(e.Exception);
        };
    }

    public static App? Instance { get; private set; }

    /// <summary>The section view models, kept for the whole run (pages come and go).</summary>
    public static Shell Shell { get; private set; } = null!;

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var (clientId, clientSecret) = Secrets.Google();
        var verbose = Environment.GetEnvironmentVariable("YT_LITE_VERBOSE") is "1" or "true";
        _core = CoreService.Start(AppPaths.Default(), clientId, clientSecret, verbose);

        var host = new AppHost(new PlayerService(_core));
        AppServices.Initialize(_core, host);
        Shell = new Shell(_core);

        _window = new MainWindow(_core);
        host.Attach(_window);
        _window.Activate();
        _ = _core.StartBackgroundAsync();
    }

    /// <summary>Another launch was redirected here.</summary>
    public void BringToFront() => _window?.DispatcherQueue.TryEnqueue(() => _window.BringToFront());
}
