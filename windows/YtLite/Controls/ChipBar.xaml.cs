using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using YtLite.ViewModels;

namespace YtLite.Controls;

/// <summary>A row of filter pills, one picked (a <see cref="ChipGroup"/>).</summary>
public sealed partial class ChipBar : UserControl
{
    public static readonly DependencyProperty GroupProperty =
        DependencyProperty.Register(nameof(Group), typeof(ChipGroup), typeof(ChipBar), new PropertyMetadata(null));

    public ChipBar()
    {
        InitializeComponent();
    }

    public ChipGroup? Group
    {
        get => (ChipGroup?)GetValue(GroupProperty);
        set => SetValue(GroupProperty, value);
    }

    private void OnChipChecked(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: Chip chip } && Group is { } group)
        {
            group.SelectedIndex = chip.Index;
        }
    }
}
