namespace YtLite;

/// <summary>
/// Where yt-lite keeps its data: <c>%LOCALAPPDATA%\yt-lite</c>, or the folder
/// in <c>YT_LITE_HOME</c> (portable mode). The core puts its database under
/// <c>data\</c> and thumbnails under <c>cache\</c>, the same places the old
/// GPUI app used, so history, subscriptions and downloads carry over.
/// </summary>
public sealed class AppPaths
{
    public AppPaths(string root)
    {
        Root = root;
        Directory.CreateDirectory(root);
    }

    public string Root { get; }

    /// <summary>The core's settings file (it holds the Google OAuth client).</summary>
    public string ConfigFile => Path.Combine(Root, "config.toml");

    /// <summary>The Windows app's own settings.</summary>
    public string SettingsFile => Path.Combine(Root, "windows-settings.json");

    public string LogFile => Path.Combine(Root, "logs", "yt-lite.log");

    public static AppPaths Default()
    {
        var home = Environment.GetEnvironmentVariable("YT_LITE_HOME");
        if (!string.IsNullOrWhiteSpace(home))
        {
            return new AppPaths(home);
        }
        var local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        return new AppPaths(Path.Combine(local, "yt-lite"));
    }

    /// <summary>
    /// The GPUI app's config.toml (<c>%APPDATA%\yt-lite\config\config.toml</c>,
    /// or <c>YT_LITE_CONFIG</c>).
    /// </summary>
    public static string LegacyConfigFile()
    {
        var overridden = Environment.GetEnvironmentVariable("YT_LITE_CONFIG");
        if (!string.IsNullOrWhiteSpace(overridden))
        {
            return overridden;
        }
        var roaming = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
        return Path.Combine(roaming, "yt-lite", "config", "config.toml");
    }

    /// <summary>
    /// On first run, copies the GPUI app's config.toml here, so its Google
    /// OAuth client and feed settings carry over. Returns the file copied.
    /// </summary>
    public string? AdoptLegacyConfig(string? legacy = null)
    {
        legacy ??= LegacyConfigFile();
        if (File.Exists(ConfigFile) || !File.Exists(legacy))
        {
            return null;
        }
        try
        {
            File.Copy(legacy, ConfigFile);
            return legacy;
        }
        catch (IOException)
        {
            return null;
        }
        catch (UnauthorizedAccessException)
        {
            return null;
        }
    }
}
