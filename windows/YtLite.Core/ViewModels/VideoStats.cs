namespace YtLite.ViewModels;

/// <summary>
/// The read-only views / likes / estimated dislikes strip on the Watch page
/// and the details pane. The core doesn't provide these counts yet, so every
/// video gets <see cref="Unknown"/> (dashes, no ratio bar); nothing is
/// fetched for them. Fill this in when the core grows them.
/// </summary>
public sealed record VideoStats(ulong? Views, ulong? Likes, ulong? DislikesEstimated)
{
    public static VideoStats Unknown { get; } = new(null, null, null);

    public string ViewsText => Views is ulong v ? VideoText.Compact(v) : "—";

    public string LikesText => Likes is ulong l ? VideoText.Compact(l) : "—";

    public string DislikesText => DislikesEstimated is ulong d ? "~" + VideoText.Compact(d) : "—";

    public bool HasRatio => Likes is ulong l && DislikesEstimated is ulong d && l + d > 0;

    /// <summary>Share of ratings that are likes (0–1).</summary>
    public double LikedFraction => HasRatio ? (double)Likes!.Value / (Likes.Value + DislikesEstimated!.Value) : 0;

    /// <summary>"98.6% liked".</summary>
    public string LikedText => HasRatio ? $"{LikedFraction * 100:0.0}% liked" : "";

    /// <summary>"5.3% of viewers rated".</summary>
    public string RatedText => HasRatio && Views is > 0
        ? $"{(double)(Likes!.Value + DislikesEstimated!.Value) / Views.Value * 100:0.0}% of viewers rated"
        : "";

    /// <summary>Star widths for the two segments of the bar (the dislike one never vanishes).</summary>
    public double LikedWeight => HasRatio ? Math.Max(LikedFraction, 0.01) : 1;

    public double DislikedWeight => HasRatio ? Math.Max(1 - LikedFraction, 0.01) : 0;
}
