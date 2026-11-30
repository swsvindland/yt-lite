using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>
/// The read-only views / likes / estimated dislikes strip on the Watch page
/// and the details pane, from the core's <see cref="VideoInfo"/>. A count that
/// is null is unknown (hidden by the creator, or not answered in time): the
/// strip leaves it out.
/// </summary>
public sealed record VideoStats(ulong? Views, ulong? Likes, ulong? DislikesEstimated, bool Live = false)
{
    public static VideoStats Unknown { get; } = new(null, null, null);

    /// <param name="live">A live stream: <see cref="Views"/> is the people watching now.</param>
    public static VideoStats From(VideoInfo info, bool live = false) => new(info.Views, info.Likes, info.Dislikes, live);

    /// <summary>"views", or "watching" for a live stream.</summary>
    public string ViewsCaption => Live ? "watching" : "views";

    public const string DislikeNote = "Estimated by Return YouTube Dislike";

    public bool IsEmpty => Views is null && Likes is null && DislikesEstimated is null;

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
