using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using YtLite.ViewModels;

namespace YtLite.Controls;

/// <summary>
/// The Watch design's stats strip: views, likes, estimated dislikes and the
/// like ratio. A count that's unknown is left out; with none, the strip hides.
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
        ViewsCaption.Text = stats.ViewsCaption;
        LikesText.Text = stats.LikesText;
        DislikesText.Text = stats.DislikesText;
        RatioPanel.Visibility = stats.HasRatio ? Visibility.Visible : Visibility.Collapsed;
        LikedColumn.Width = new GridLength(stats.LikedWeight, GridUnitType.Star);
        DislikedColumn.Width = stats.HasRatio ? new GridLength(stats.DislikedWeight, GridUnitType.Star) : new GridLength(0);
        LikedText.Text = stats.LikedText;
        RatedText.Text = stats.RatedText;
        AutomationProperties.SetName(RatioBar, stats.LikedText);
        ViewsPanel.Visibility = stats.Views is null ? Visibility.Collapsed : Visibility.Visible;
        LikesPanel.Visibility = stats.Likes is null ? Visibility.Collapsed : Visibility.Visible;
        DislikesPanel.Visibility = stats.DislikesEstimated is null ? Visibility.Collapsed : Visibility.Visible;
        ToolTipService.SetToolTip(DislikesPanel, VideoStats.DislikeNote);
        AutomationProperties.SetHelpText(DislikesPanel, VideoStats.DislikeNote);
        Card.Visibility = stats.IsEmpty ? Visibility.Collapsed : Visibility.Visible;
    }
}
