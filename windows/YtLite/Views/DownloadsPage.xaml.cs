using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class DownloadsPage : Page
{
    public DownloadsPage()
    {
        InitializeComponent();
    }

    public DownloadsViewModel ViewModel { get; } = App.Shell.Downloads;

    protected override void OnNavigatedTo(NavigationEventArgs e) => _ = ViewModel.LoadAsync();

    private static DownloadItem? ItemOf(object sender) => (sender as FrameworkElement)?.DataContext as DownloadItem;

    private void OnPlayClick(object sender, RoutedEventArgs e) => ViewModel.PlayCommand.Execute(ItemOf(sender));

    private void OnRetryClick(object sender, RoutedEventArgs e) => ViewModel.RetryCommand.Execute(ItemOf(sender));

    private void OnRemoveClick(object sender, RoutedEventArgs e) => ViewModel.RemoveCommand.Execute(ItemOf(sender));
}
