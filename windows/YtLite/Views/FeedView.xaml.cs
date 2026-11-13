using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class FeedView : UserControl
{
    public FeedView()
    {
        InitializeComponent();
    }

    /// <summary>Set by the page before it loads.</summary>
    public FeedViewModel ViewModel { get; set; } = null!;

    private void OnChannelsClick(object sender, RoutedEventArgs e) => MainWindow.Instance?.Navigate(typeof(ChannelsPage));
}
