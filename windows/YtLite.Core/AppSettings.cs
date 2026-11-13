using System.ComponentModel;
using System.Text.Json;
using System.Text.Json.Serialization;
using CommunityToolkit.Mvvm.ComponentModel;

namespace YtLite;

/// <summary>
/// The Windows app's settings, saved as JSON next to the core's data on
/// every change. (An unpackaged app has no ApplicationData.LocalSettings.)
/// </summary>
public sealed partial class AppSettings : ObservableObject
{
    /// <summary>Highest video quality, e.g. 1080 for 1080p.</summary>
    [ObservableProperty] public partial int MaxHeight { get; set; } = 1080;

    /// <summary>Play just the sound by default (podcasts).</summary>
    [ObservableProperty] public partial bool AudioOnly { get; set; }

    [ObservableProperty] public partial bool HideWatched { get; set; }

    /// <summary>Leave mass-produced channels out of For you, Explore and Search.</summary>
    [ObservableProperty] public partial bool HideLowEffort { get; set; } = true;

    /// <summary>Video quality of new downloads (H.264 tops out at 1080p).</summary>
    [ObservableProperty] public partial int DownloadQuality { get; set; } = 720;

    /// <summary>Keep what you're likely to watch next downloaded.</summary>
    [ObservableProperty] public partial bool SmartDownloads { get; set; }

    /// <summary>Storage for smart downloads, in GB.</summary>
    [ObservableProperty] public partial int SmartGigabytes { get; set; } = 5;

    [ObservableProperty] public partial double Volume { get; set; } = 1.0;

    /// <summary>The main window's last size and place (physical pixels).</summary>
    [ObservableProperty] public partial WindowPlacement? Window { get; set; }

    [JsonIgnore] public string? FilePath { get; private set; }

    public static AppSettings Load(string path)
    {
        AppSettings settings;
        try
        {
            settings = File.Exists(path)
                ? JsonSerializer.Deserialize(File.ReadAllText(path), SettingsJson.Default.AppSettings) ?? new()
                : new();
        }
        catch (Exception e) when (e is JsonException or IOException or UnauthorizedAccessException)
        {
            settings = new();
        }
        settings.FilePath = path;
        settings.PropertyChanged += (_, _) => settings.Save();
        return settings;
    }

    public void Save()
    {
        if (FilePath is null)
        {
            return;
        }
        try
        {
            var tmp = FilePath + ".tmp";
            File.WriteAllText(tmp, JsonSerializer.Serialize(this, SettingsJson.Default.AppSettings));
            File.Move(tmp, FilePath, overwrite: true);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            // Settings are a convenience; never fail the app over them.
        }
    }
}

public sealed record WindowPlacement(int X, int Y, int Width, int Height, bool Maximized);

[JsonSourceGenerationOptions(WriteIndented = true)]
[JsonSerializable(typeof(AppSettings))]
internal sealed partial class SettingsJson : JsonSerializerContext;
