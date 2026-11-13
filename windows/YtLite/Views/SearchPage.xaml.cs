using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class SearchPage : Page
{
    public SearchPage()
    {
        InitializeComponent();
    }

    public SearchViewModel ViewModel { get; } = App.Shell.Search;

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        // Ctrl+F lands here ready to type.
        DispatcherQueue.TryEnqueue(() => Box.Focus(Microsoft.UI.Xaml.FocusState.Programmatic));
    }

    private void OnQuerySubmitted(AutoSuggestBox sender, AutoSuggestBoxQuerySubmittedEventArgs args)
    {
        ViewModel.Query = args.QueryText;
        _ = ViewModel.SearchAsync();
    }

    private void OnChannelClick(object sender, ItemClickEventArgs e) => ViewModel.OpenChannelCommand.Execute(e.ClickedItem);
}
