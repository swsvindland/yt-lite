using System.Globalization;
using System.Text;
using YtLite.Interop;

namespace YtLite;

/// <summary>How videos, channels and sizes read in the UI.</summary>
public static class VideoText
{
    /// <summary>480×360 with letterbox bars, which the cards' UniformToFill crops away (sharper than mqdefault on a desktop).</summary>
    public static string ThumbnailUrl(string videoId) => $"https://i.ytimg.com/vi/{videoId}/hqdefault.jpg";

    /// <summary>The details pane and the player's poster.</summary>
    public static string LargeThumbnailUrl(string videoId) => $"https://i.ytimg.com/vi/{videoId}/hqdefault.jpg";

    /// <summary>Exactly 16:9 (320×180), for the Windows media flyout, which doesn't crop.</summary>
    public static string FlyoutThumbnailUrl(string videoId) => $"https://i.ytimg.com/vi/{videoId}/mqdefault.jpg";

    public static string WatchUrl(string videoId) => $"https://www.youtube.com/watch?v={videoId}";

    public static string ChannelUrl(string channelId) => $"https://www.youtube.com/channel/{channelId}";

    /// <summary>"12:34", "1:02:03", or "LIVE".</summary>
    public static string? Duration(Video v)
    {
        if (v.Live)
        {
            return "LIVE";
        }
        return v.DurationSecs is uint secs and > 0 ? Clock(secs) : null;
    }

    public static string Clock(double seconds)
    {
        var s = (long)Math.Max(0, seconds);
        var (h, m, rest) = (s / 3600, s % 3600 / 60, s % 60);
        return h > 0 ? $"{h}:{m:00}:{rest:00}" : $"{m}:{rest:00}";
    }

    /// <summary>Where playback stopped, if it stopped partway and the length is known.</summary>
    public static double? ResumeSeconds(Video v) =>
        !v.Watched && v.Progress is double p and > 0 and < 1 && v.DurationSecs is uint d and > 0 ? p * d : null;

    /// <summary>"3 days ago".</summary>
    public static string Age(Video v) => Relative(v.Published);

    /// <summary>"watched 2 hours ago" (History).</summary>
    public static string? WatchedAgo(Video v) => v.LastPlayed is long t ? $"watched {Relative(t)}" : null;

    /// <summary>"Published 8 Nov 2026 · 3 days ago".</summary>
    public static string Published(Video v)
    {
        var date = DateTimeOffset.FromUnixTimeSeconds(v.Published).ToLocalTime();
        return $"Published {date.ToString("d MMM yyyy", CultureInfo.CurrentCulture)} · {Relative(v.Published)}";
    }

    public static string Relative(long unixSeconds, DateTimeOffset? now = null)
    {
        var secs = Math.Max(0, ((now ?? DateTimeOffset.UtcNow).ToUnixTimeSeconds() - unixSeconds));
        static string Ago(long n, string unit) => n == 1 ? $"1 {unit} ago" : $"{n} {unit}s ago";
        return secs switch
        {
            < 60 => "just now",
            < 3600 => Ago(secs / 60, "minute"),
            < 86_400 => Ago(secs / 3600, "hour"),
            < 7 * 86_400 => Ago(secs / 86_400, "day"),
            < 30 * 86_400 => Ago(secs / (7 * 86_400), "week"),
            < 365 * 86_400 => Ago(Math.Max(1, secs / (30 * 86_400)), "month"),
            _ => Ago(secs / (365 * 86_400), "year"),
        };
    }

    /// <summary>"412K", "1.2M", "21.4K", "312".</summary>
    public static string Compact(ulong n) => n switch
    {
        < 1_000 => n.ToString(CultureInfo.CurrentCulture),
        < 1_000_000 => Scaled(n / 1_000d, "K"),
        < 1_000_000_000 => Scaled(n / 1_000_000d, "M"),
        _ => Scaled(n / 1_000_000_000d, "B"),
    };

    private static string Scaled(double value, string suffix) =>
        (value < 100 ? value.ToString("0.#", CultureInfo.CurrentCulture) : Math.Floor(value).ToString("0", CultureInfo.CurrentCulture)) + suffix;

    /// <summary>"184K subscribers · 312 videos · since 2017".</summary>
    public static string ChannelFacts(Channel c)
    {
        var parts = new List<string>();
        if (c.Subscribers is ulong subs)
        {
            parts.Add($"{Compact(subs)} subscriber{(subs == 1 ? "" : "s")}");
        }
        if (c.VideoCount is ulong videos)
        {
            parts.Add($"{Compact(videos)} video{(videos == 1 ? "" : "s")}");
        }
        if (c.Joined is long joined)
        {
            parts.Add($"since {DateTimeOffset.FromUnixTimeSeconds(joined).Year}");
        }
        return string.Join(" · ", parts);
    }

    public static string Initial(string name)
    {
        foreach (var rune in name.EnumerateRunes())
        {
            if (Rune.IsLetterOrDigit(rune))
            {
                return rune.ToString().ToUpper(CultureInfo.CurrentCulture);
            }
        }
        return "?";
    }

    public static string Bytes(ulong bytes) => bytes switch
    {
        < 1_000_000 => $"{bytes / 1_000d:0} KB",
        < 1_000_000_000 => $"{bytes / 1_000_000d:0} MB",
        _ => $"{bytes / 1_000_000_000d:0.0} GB",
    };

    /// <summary>A readable message for errors from the core.</summary>
    public static string Describe(Exception e) => e switch
    {
        FfiException.NotSignedIn => "Sign in with Google in Settings to load your subscriptions.",
        FfiException.Failed f => f.reason,
        AggregateException { InnerException: { } inner } => Describe(inner),
        DllNotFoundException => "yt_lite_ffi.dll is missing. Rebuild with scripts/build-windows.ps1.",
        _ => e.Message,
    };

    public static bool IsCancelled(Exception e) =>
        e is FfiException.Failed f && f.reason.Contains("cancelled", StringComparison.OrdinalIgnoreCase);
}
