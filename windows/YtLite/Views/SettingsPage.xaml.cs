using Microsoft.UI.Xaml.Controls;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class SettingsPage : Page
{
    public SettingsPage()
    {
        InitializeComponent();
    }

    public SettingsViewModel ViewModel { get; } = App.Shell.Settings;
}
