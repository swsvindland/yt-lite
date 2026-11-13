using System.ComponentModel;
using System.Diagnostics;
using Windows.ApplicationModel.DataTransfer;
using YtLite.Playback;
using YtLite.Views;

namespace YtLite;

/// <summary>What the view models ask of the app: clipboard, browser, navigation, the player.</summary>
public sealed class AppHost(PlayerService player) : IAppHost
{
    private MainWindow? _window;

    public PlayerService PlayerService { get; } = player;

    public IVideoPlayer Player => PlayerService;

    public void Attach(MainWindow window) => _window = window;

    public void CopyText(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
        _window?.ShowNotice("Link copied");
    }

    public Task LaunchAsync(string target)
    {
        try
        {
            // The default browser for URLs; Explorer for files and folders.
            Process.Start(new ProcessStartInfo(target) { UseShellExecute = true });
        }
        catch (Exception e) when (e is Win32Exception or InvalidOperationException)
        {
            AppServices.Core.ErrorMessage = $"Couldn't open {target}: {e.Message}";
        }
        return Task.CompletedTask;
    }

    public void ShowWatch() => _window?.Navigate(typeof(WatchPage));

    public void ShowChannel(string channelId, string title) =>
        _window?.Navigate(typeof(ChannelPage), new ChannelRoute(channelId, title));
}

/// <summary>The Channel page's navigation parameter.</summary>
public sealed record ChannelRoute(string Id, string Title);
