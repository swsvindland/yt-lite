using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;

namespace YtLite.Views;

public sealed partial class ForYouPage : Page
{
    public ForYouPage()
    {
        InitializeComponent();
        // Before the view loads (its x:Bind reads this then).
        Feed.ViewModel = App.Shell.ForYou;
    }

    protected override void OnNavigatedTo(NavigationEventArgs e) => _ = Feed.ViewModel.AppearedAsync();
}
