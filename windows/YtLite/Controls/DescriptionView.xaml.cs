using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using YtLite.Interop;
using YtLite.ViewModels;

namespace YtLite.Controls;

/// <summary>
/// A video's description from the core's parts. Starts at six lines, with
/// "Show more" when six lines cut it off.
/// </summary>
public sealed partial class DescriptionView : UserControl
{
    public static readonly DependencyProperty PartsProperty = DependencyProperty.Register(
        nameof(Parts), typeof(IReadOnlyList<DescriptionPart>), typeof(DescriptionView),
        new PropertyMetadata(null, (d, _) => ((DescriptionView)d).Rebuild()));

    public static readonly DependencyProperty DetailsProperty = DependencyProperty.Register(
        nameof(Details), typeof(VideoDetailsViewModel), typeof(DescriptionView), new PropertyMetadata(null));

    private bool _expanded;

    public DescriptionView()
    {
        InitializeComponent();
        // Re-measured by WinUI on every layout (a resize included).
        Body.IsTextTrimmedChanged += (_, _) => UpdateMoreButton();
    }

    public IReadOnlyList<DescriptionPart>? Parts
    {
        get => (IReadOnlyList<DescriptionPart>?)GetValue(PartsProperty);
        set => SetValue(PartsProperty, value);
    }

    /// <summary>Whose video a timestamp seeks (or starts).</summary>
    public VideoDetailsViewModel? Details
    {
        get => (VideoDetailsViewModel?)GetValue(DetailsProperty);
        set => SetValue(DetailsProperty, value);
    }

    private void Rebuild()
    {
        var parts = Parts ?? [];
        var paragraph = new Paragraph();
        foreach (var part in parts)
        {
            switch (part.Link)
            {
                case DescriptionLink.Url url when Uri.TryCreate(url.UrlValue, UriKind.Absolute, out var uri):
                    var link = new Hyperlink { NavigateUri = uri };
                    link.Inlines.Add(new Run { Text = part.Text });
                    ToolTipService.SetToolTip(link, url.UrlValue);
                    paragraph.Inlines.Add(link);
                    break;
                case DescriptionLink.Seek seek:
                    var stamp = new Hyperlink();
                    stamp.Inlines.Add(new Run { Text = part.Text });
                    stamp.Click += (_, _) => _ = Details?.SeekAsync(seek.Secs);
                    paragraph.Inlines.Add(stamp);
                    break;
                default:
                    paragraph.Inlines.Add(new Run { Text = part.Text });
                    break;
            }
        }
        Body.Blocks.Clear();
        Body.Blocks.Add(paragraph);

        _expanded = false;
        ApplyExpanded();
    }

    private void OnMoreClick(object sender, RoutedEventArgs e)
    {
        _expanded = !_expanded;
        ApplyExpanded();
    }

    private void ApplyExpanded()
    {
        Body.MaxLines = _expanded ? 0 : 6;
        MoreButton.Content = _expanded ? "Show less" : "Show more";
        UpdateMoreButton();
    }

    private void UpdateMoreButton() =>
        MoreButton.Visibility = _expanded || Body.IsTextTrimmed ? Visibility.Visible : Visibility.Collapsed;
}
