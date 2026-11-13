using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;

namespace YtLite.Views;

public sealed partial class SubscriptionsPage : Page
{
    public SubscriptionsPage()
    {
        InitializeComponent();
        // Before the view loads (its x:Bind reads this then).
        Feed.ViewModel = App.Shell.Subscriptions;
    }

    protected override void OnNavigatedTo(NavigationEventArgs e) => _ = Feed.ViewModel.AppearedAsync();
}
