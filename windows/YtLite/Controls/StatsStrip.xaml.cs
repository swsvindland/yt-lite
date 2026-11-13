using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using YtLite.ViewModels;

namespace YtLite.Controls;

/// <summary>
/// The Watch design's stats strip. The core has no view or like counts yet,
/// so it shows dashes (and says why on hover) until <see cref="VideoStats"/>
/// carries numbers.
/// </summary>
public sealed partial class StatsStrip : UserControl
{
    public static readonly DependencyProperty StatsProperty = DependencyProperty.Register(
        nameof(Stats), typeof(VideoStats), typeof(StatsStrip),
        new PropertyMetadata(VideoStats.Unknown, (d, _) => ((StatsStrip)d).Update()));

    public StatsStrip()
    {
        InitializeComponent();
        Update();
    }

    public VideoStats? Stats
    {
        get => (VideoStats?)GetValue(StatsProperty);
        set => SetValue(StatsProperty, value);
    }

    private void Update()
    {
        var stats = Stats ?? VideoStats.Unknown;
        ViewsText.Text = stats.ViewsText;
        LikesText.Text = stats.LikesText;
        DislikesText.Text = stats.DislikesText;
        RatioPanel.Visibility = stats.HasRatio ? Visibility.Visible : Visibility.Collapsed;
        LikedColumn.Width = new GridLength(stats.LikedWeight, GridUnitType.Star);
        DislikedColumn.Width = stats.HasRatio ? new GridLength(stats.DislikedWeight, GridUnitType.Star) : new GridLength(0);
        LikedText.Text = stats.LikedText;
        RatedText.Text = stats.RatedText;
        AutomationProperties.SetName(RatioBar, stats.LikedText);
        var unknown = stats.Views is null && !stats.HasRatio;
        ToolTipService.SetToolTip(Card, unknown ? "yt-lite doesn't load view and like counts yet." : null);
    }
}
