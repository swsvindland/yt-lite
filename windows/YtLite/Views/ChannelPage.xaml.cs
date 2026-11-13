using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class ChannelPage : Page
{
    public ChannelPage()
    {
        InitializeComponent();
    }

    /// <summary>Set in OnNavigatedTo, before the page loads and binds.</summary>
    public ChannelViewModel ViewModel { get; private set; } = null!;

    public string? ChannelId => ViewModel?.ChannelId;

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        var route = (ChannelRoute)e.Parameter;
        ViewModel = App.Shell.Channel(route.Id, route.Title, out var fresh);
        if (fresh)
        {
            _ = ViewModel.LoadAsync();
        }
    }

    private void OnNearEnd(object? sender, EventArgs e) => _ = ViewModel.LoadMoreAsync();
}
