using YtLite.Interop;

namespace YtLite;

/// <summary>What the view models need from the WinUI app (or a test).</summary>
public interface IAppHost
{
    void CopyText(string text);

    /// <summary>Opens a URL in the default browser, or a file or folder (Explorer).</summary>
    Task LaunchAsync(string target);

    /// <summary>Shows the Watch page (the player).</summary>
    void ShowWatch();

    void ShowChannel(string channelId, string title);

    IVideoPlayer Player { get; }
}

/// <summary>The app's MediaPlayer.</summary>
public interface IVideoPlayer
{
    /// <summary>Starts <paramref name="playable"/> at its <c>StartSecs</c>.</summary>
    void Open(Playable playable, Video video);

    void TogglePlayPause();

    /// <summary>Jumps to <paramref name="secs"/>; false if nothing seekable is open.</summary>
    bool SeekTo(double secs);

    /// <summary>Saves where it got to and unloads it.</summary>
    void Stop();
}
