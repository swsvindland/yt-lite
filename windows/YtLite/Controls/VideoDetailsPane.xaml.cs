using System.Windows.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using YtLite.ViewModels;

namespace YtLite.Controls;

public sealed partial class VideoDetailsPane : UserControl
{
    public static readonly DependencyProperty ViewModelProperty =
        DependencyProperty.Register(nameof(ViewModel), typeof(VideoDetailsViewModel), typeof(VideoDetailsPane), new PropertyMetadata(null));

    public static readonly DependencyProperty CloseCommandProperty =
        DependencyProperty.Register(nameof(CloseCommand), typeof(ICommand), typeof(VideoDetailsPane), new PropertyMetadata(null));

    public VideoDetailsPane()
    {
        InitializeComponent();
    }

    public VideoDetailsViewModel? ViewModel
    {
        get => (VideoDetailsViewModel?)GetValue(ViewModelProperty);
        set => SetValue(ViewModelProperty, value);
    }

    public ICommand? CloseCommand
    {
        get => (ICommand?)GetValue(CloseCommandProperty);
        set => SetValue(CloseCommandProperty, value);
    }
}
