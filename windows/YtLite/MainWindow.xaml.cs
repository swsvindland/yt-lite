using System.Runtime.InteropServices;
using CommunityToolkit.Mvvm.Messaging;
using Microsoft.UI;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;
using Microsoft.UI.Xaml.Navigation;
using Windows.Graphics;
using Windows.System;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;
using YtLite.ViewModels;
using YtLite.Views;

namespace YtLite;

/// <summary>
/// The window: Mica, our title bar, the NavigationView sidebar and its
/// Frame, the error bar and the now-playing bar.
/// </summary>
public sealed partial class MainWindow : Window
{
    /// <summary>Sidebar sections by their item's Tag.</summary>
    private static readonly Dictionary<string, Type> Sections = new()
    {
        ["subscriptions"] = typeof(SubscriptionsPage),
        ["foryou"] = typeof(ForYouPage),
        ["explore"] = typeof(ExplorePage),
        ["search"] = typeof(SearchPage),
        ["history"] = typeof(HistoryPage),
        ["downloads"] = typeof(DownloadsPage),
    };

    private bool _syncingNav;
    private bool _fullScreen;
    /// <summary>Maximized before full screen: maximize again after.</summary>
    private bool _maximizedBeforeFullScreen;
    private DispatcherQueueTimer? _noticeTimer;

    public MainWindow(CoreService core)
    {
        Core = core;
        Instance = this;
        InitializeComponent();

        if (TintedMicaBackdrop.IsSupported)
        {
            SystemBackdrop = new TintedMicaBackdrop();
        }
        else
        {
            Root.Background = (Brush)Application.Current.Resources["SurfaceBrush"];
        }
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        var titleBar = AppWindow.TitleBar;
        titleBar.PreferredHeightOption = TitleBarHeightOption.Tall;
        titleBar.ButtonBackgroundColor = Colors.Transparent;
        titleBar.ButtonInactiveBackgroundColor = Colors.Transparent;
        titleBar.ButtonForegroundColor = Colors.White;
        titleBar.ButtonInactiveForegroundColor = ColorHelper.FromArgb(0xFF, 0xA0, 0xA0, 0xA8);
        titleBar.ButtonHoverBackgroundColor = ColorHelper.FromArgb(0x22, 0xFF, 0xFF, 0xFF);
        titleBar.ButtonPressedBackgroundColor = ColorHelper.FromArgb(0x33, 0xFF, 0xFF, 0xFF);
        var icon = Path.Combine(AppContext.BaseDirectory, "Assets", "yt-lite.ico");
        if (File.Exists(icon))
        {
            AppWindow.SetIcon(icon);
        }
        RestorePlacement();

        // Back: Alt+← and the mouse's back button, as well as the sidebar's.
        var back = new KeyboardAccelerator { Key = VirtualKey.Left, Modifiers = VirtualKeyModifiers.Menu };
        back.Invoked += (_, args) => args.Handled = GoBack();
        Root.KeyboardAccelerators.Add(back);
        Root.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, e) =>
        {
            if (e.GetCurrentPoint(Root).Properties.IsXButton1Pressed)
            {
                e.Handled = GoBack();
            }
        }), handledEventsToo: true);

        Watch.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(WatchViewModel.HasVideo) or "")
            {
                UpdateNowPlaying();
            }
        };
        // Signing in happens in the browser: come back to the front after.
        WeakReferenceMessenger.Default.Register<MainWindow, SignedInMessage>(this, static (window, message) =>
        {
            if (message.SignedIn)
            {
                window.BringToFront();
            }
        });
        Root.Loaded += (_, _) =>
        {
            Nav.SelectedItem = Nav.MenuItems[0];
            App.Shell.Subscriptions.StartAutoRefresh();
        };
        Closed += OnClosed;
    }

    public static MainWindow? Instance { get; private set; }

    public CoreService Core { get; }

    public WatchViewModel Watch => AppServices.Watch;

    public void Navigate(Type page, object? parameter = null)
    {
        if (page == typeof(ChannelPage))
        {
            if (ContentFrame.Content is ChannelPage open && parameter is ChannelRoute route && open.ChannelId == route.Id)
            {
                return;
            }
        }
        else if (ContentFrame.CurrentSourcePageType == page)
        {
            return;
        }
        var section = Sections.ContainsValue(page) || page == typeof(SettingsPage);
        NavigationTransitionInfo transition = section ? new SuppressNavigationTransitionInfo() : new DrillInNavigationTransitionInfo();
        ContentFrame.Navigate(page, parameter, transition);
    }

    private bool GoBack()
    {
        if (!ContentFrame.CanGoBack)
        {
            return false;
        }
        ContentFrame.GoBack();
        return true;
    }

    private void OnBackRequested(NavigationView sender, NavigationViewBackRequestedEventArgs args) => GoBack();

    private void OnNavSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (_syncingNav)
        {
            return;
        }
        if (args.IsSettingsSelected)
        {
            Navigate(typeof(SettingsPage));
        }
        else if (args.SelectedItem is NavigationViewItem { Tag: string tag } && Sections.TryGetValue(tag, out var page))
        {
            Navigate(page);
        }
    }

    /// <summary>Keeps the sidebar's selection on the page shown (Back, Channel, Watch).</summary>
    private void OnNavigated(object sender, NavigationEventArgs e)
    {
        Nav.IsBackEnabled = ContentFrame.CanGoBack;
        _syncingNav = true;
        try
        {
            Nav.SelectedItem = e.SourcePageType == typeof(SettingsPage)
                ? Nav.SettingsItem
                : Nav.MenuItems.OfType<NavigationViewItem>().FirstOrDefault(i => i.Tag is string tag && Sections[tag] == e.SourcePageType);
        }
        finally
        {
            _syncingNav = false;
        }
        UpdateNowPlaying();
    }

    private void OnSearchAccelerator(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        Navigate(typeof(SearchPage));
        args.Handled = true;
    }

    private void UpdateNowPlaying() =>
        NowPlayingBar.Visibility = Watch.HasVideo && ContentFrame.Content is not WatchPage && !_fullScreen
            ? Visibility.Visible
            : Visibility.Collapsed;

    /// <summary>The Watch page's full screen: no title bar or sidebar, the full-screen presenter.</summary>
    public void SetFullScreen(bool on)
    {
        if (on == _fullScreen)
        {
            return;
        }
        _fullScreen = on;
        if (on)
        {
            _maximizedBeforeFullScreen = AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Maximized };
            AppWindow.SetPresenter(AppWindowPresenterKind.FullScreen);
        }
        else
        {
            AppWindow.SetPresenter(AppWindowPresenterKind.Default);
            if (_maximizedBeforeFullScreen && AppWindow.Presenter is OverlappedPresenter overlapped)
            {
                overlapped.Maximize();
            }
        }
        AppTitleBar.Visibility = on ? Visibility.Collapsed : Visibility.Visible;
        Nav.IsPaneVisible = !on;
        Nav.IsBackButtonVisible = on ? NavigationViewBackButtonVisible.Collapsed : NavigationViewBackButtonVisible.Auto;
        UpdateNowPlaying();
    }

    /// <summary>A brief confirmation ("Link copied").</summary>
    public void ShowNotice(string message)
    {
        Notice.Message = message;
        Notice.IsOpen = true;
        if (_noticeTimer is null)
        {
            _noticeTimer = DispatcherQueue.CreateTimer();
            _noticeTimer.Interval = TimeSpan.FromSeconds(2.5);
            _noticeTimer.IsRepeating = false;
            _noticeTimer.Tick += (_, _) => Notice.IsOpen = false;
        }
        _noticeTimer.Stop();
        _noticeTimer.Start();
    }

    private void OnErrorClosed(InfoBar sender, InfoBarClosedEventArgs args) => Core.ErrorMessage = null;

    public void BringToFront()
    {
        if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
        {
            presenter.Restore();
        }
        Activate();
        SetForegroundWindow(WinRT.Interop.WindowNative.GetWindowHandle(this));
    }

    private void RestorePlacement()
    {
        var saved = Core.Settings.Window;
        if (saved is { Width: > 320, Height: > 240 })
        {
            var rect = new RectInt32(saved.X, saved.Y, saved.Width, saved.Height);
            // Only if it's still on a screen (a monitor may have gone).
            if (DisplayArea.GetFromRect(rect, DisplayAreaFallback.None) is not null)
            {
                AppWindow.MoveAndResize(rect);
                if (saved.Maximized && AppWindow.Presenter is OverlappedPresenter overlapped)
                {
                    overlapped.Maximize();
                }
                return;
            }
        }
        var scale = GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(this)) / 96.0;
        var work = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary).WorkArea;
        var width = Math.Min((int)(1360 * scale), work.Width);
        var height = Math.Min((int)(860 * scale), work.Height);
        AppWindow.MoveAndResize(new RectInt32(work.X + (work.Width - width) / 2, work.Y + (work.Height - height) / 2, width, height));
    }

    private void SavePlacement()
    {
        if (_fullScreen)
        {
            return;
        }
        if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Maximized })
        {
            // Keep the restored size from before; just remember it was maximized.
            Core.Settings.Window = Core.Settings.Window is { } before ? before with { Maximized = true } : null;
            return;
        }
        var position = AppWindow.Position;
        var size = AppWindow.Size;
        Core.Settings.Window = new WindowPlacement(position.X, position.Y, size.Width, size.Height, false);
    }

    private void OnClosed(object sender, WindowEventArgs args)
    {
        var host = (AppHost)AppServices.Host;
        host.PlayerService.SaveNow();
        SavePlacement();
        host.PlayerService.Dispose();
        Core.Dispose();
    }

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern bool SetForegroundWindow(IntPtr hwnd);
}
