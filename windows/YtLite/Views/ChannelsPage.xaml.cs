using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class ChannelsPage : Page
{
    public ChannelsPage()
    {
        InitializeComponent();
    }

    public ChannelsViewModel ViewModel { get; } = App.Shell.Channels;

    protected override void OnNavigatedTo(NavigationEventArgs e) => _ = ViewModel.LoadAsync();

    private void OnChannelClick(object sender, ItemClickEventArgs e) => ViewModel.OpenCommand.Execute(e.ClickedItem);

    private void OnUnsubscribeClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: ChannelItem item })
        {
            ViewModel.UnsubscribeCommand.Execute(item);
        }
    }
}
