using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class ExplorePage : Page
{
    public ExplorePage()
    {
        InitializeComponent();
    }

    public ExploreViewModel ViewModel { get; } = App.Shell.Explore;

    protected override void OnNavigatedTo(NavigationEventArgs e) => _ = ViewModel.AppearedAsync();
}
