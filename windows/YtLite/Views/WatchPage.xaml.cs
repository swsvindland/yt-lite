using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using YtLite.Playback;
using YtLite.ViewModels;

namespace YtLite.Views;

public sealed partial class WatchPage : Page
{
    /// <summary>Wider than this, Up next sits beside the player.</summary>
    private const double WideWidth = 1200;
    private const double UpNextWidth = 380;
    /// <summary>The player never takes more of the page's height than this.</summary>
    private const double MaxPlayerShare = 0.72;

    private readonly PlayerService _player = ((AppHost)AppServices.Host).PlayerService;
    private bool _fullScreen;

    public WatchPage()
    {
        InitializeComponent();
        PlayerElement.SetMediaPlayer(_player.Player);
        var controls = PlayerElement.TransportControls;
        controls.IsZoomButtonVisible = false;
        controls.IsCompact = false;
        controls.IsSkipBackwardButtonVisible = true;
        controls.IsSkipBackwardEnabled = true;
        controls.IsSkipForwardButtonVisible = true;
        controls.IsSkipForwardEnabled = true;
        controls.IsPlaybackRateButtonVisible = true;
        controls.IsPlaybackRateEnabled = true;

        // Full screen is ours (the window's full-screen presenter, the page
        // showing just the player): the transport controls' full-window
        // button (WinUI 3 has no way to hide it) toggles that instead.
        PlayerElement.RegisterPropertyChangedCallback(MediaPlayerElement.IsFullWindowProperty, (element, _) =>
        {
            if (PlayerElement.IsFullWindow)
            {
                PlayerElement.IsFullWindow = false;
                SetFullScreen(!_fullScreen);
            }
        });
        PlayerElement.AddHandler(DoubleTappedEvent, new DoubleTappedEventHandler((_, e) =>
        {
            SetFullScreen(!_fullScreen);
            e.Handled = true;
        }), handledEventsToo: true);
        // Before the scroller or a focused button acts on the key.
        PreviewKeyDown += OnPageKeyDown;
    }

    public WatchViewModel ViewModel { get; } = AppServices.Watch;

    public bool IsFullScreen => _fullScreen;

    protected override void OnNavigatedTo(Microsoft.UI.Xaml.Navigation.NavigationEventArgs e)
    {
        Scroller.ChangeView(null, 0, null, disableAnimation: true);
        DispatcherQueue.TryEnqueue(() => PlayerElement.Focus(FocusState.Programmatic));
    }

    protected override void OnNavigatedFrom(Microsoft.UI.Xaml.Navigation.NavigationEventArgs e)
    {
        if (_fullScreen)
        {
            SetFullScreen(false);
        }
    }

    /// <summary>The window's presenter goes full screen; the page shows just the player.</summary>
    public void SetFullScreen(bool on)
    {
        if (on == _fullScreen)
        {
            return;
        }
        _fullScreen = on;
        MainWindow.Instance?.SetFullScreen(on);
        DetailsPanel.Visibility = on ? Visibility.Collapsed : Visibility.Visible;
        MainPanel.Padding = on ? new Thickness(0) : new Thickness(28, 24, 28, 32);
        MainPanel.MaxWidth = on ? double.PositiveInfinity : 1280;
        PlayerHost.CornerRadius = on ? new CornerRadius(0) : new CornerRadius(12);
        FullScreenIcon.Glyph = on ? "\uE73F" : "\uE740"; // BackToWindow, FullScreen
        Scroller.VerticalScrollMode = on ? ScrollMode.Disabled : ScrollMode.Enabled;
        Scroller.VerticalScrollBarVisibility = on ? ScrollBarVisibility.Disabled : ScrollBarVisibility.Auto;
        Scroller.ChangeView(null, 0, null, disableAnimation: true);
        ArrangeColumns();
    }

    private void OnFullScreenClick(object sender, RoutedEventArgs e) => SetFullScreen(!_fullScreen);

    private void OnRootSizeChanged(object sender, SizeChangedEventArgs e) => ArrangeColumns();

    /// <summary>Up next beside or below; the player at 16:9 within the page.</summary>
    private void ArrangeColumns()
    {
        var wide = !_fullScreen && Root.ActualWidth >= WideWidth;
        UpNextColumn.Width = new GridLength(wide ? UpNextWidth : 0);
        Grid.SetColumn(UpNextPanel, wide ? 1 : 0);
        Grid.SetRow(UpNextPanel, wide ? 0 : 1);
        UpNextPanel.Padding = wide ? new Thickness(0, 24, 28, 32) : new Thickness(28, 0, 28, 32);
        UpNextPanel.Opacity = _fullScreen ? 0 : 1;
        UpNextPanel.IsHitTestVisible = !_fullScreen;

        if (_fullScreen)
        {
            PlayerHost.Height = Math.Max(1, Root.ActualHeight);
            return;
        }
        var columnWidth = Root.ActualWidth - (wide ? UpNextWidth + Columns.ColumnSpacing : 0);
        var width = Math.Min(columnWidth, MainPanel.MaxWidth) - MainPanel.Padding.Left - MainPanel.Padding.Right;
        var height = Math.Min(width * 9 / 16, Root.ActualHeight * MaxPlayerShare);
        PlayerHost.Height = Math.Max(180, Math.Floor(height));
    }

    private void OnUpNextClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: VideoItem item })
        {
            ViewModel.PlayUpNextCommand.Execute(item);
        }
    }

    /// <summary>Space/K, J/L, ←/→, F, M, N, Esc (the old desktop player's keys).</summary>
    private void OnPageKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var player = _player.Player;
        // The seek bar and the volume slider use the arrows themselves.
        if (e.OriginalSource is Slider && e.Key is VirtualKey.Left or VirtualKey.Right)
        {
            return;
        }
        switch (e.Key)
        {
            case VirtualKey.Space when e.OriginalSource is not ButtonBase:
            case VirtualKey.K:
                _player.TogglePlayPause();
                break;
            case VirtualKey.J:
                _player.SeekBy(TimeSpan.FromSeconds(-10));
                break;
            case VirtualKey.L:
                _player.SeekBy(TimeSpan.FromSeconds(10));
                break;
            case VirtualKey.Left:
                _player.SeekBy(TimeSpan.FromSeconds(-5));
                break;
            case VirtualKey.Right:
                _player.SeekBy(TimeSpan.FromSeconds(5));
                break;
            case VirtualKey.F:
            case VirtualKey.F11:
                SetFullScreen(!_fullScreen);
                break;
            case VirtualKey.Escape when _fullScreen:
                SetFullScreen(false);
                break;
            case VirtualKey.M:
                player.IsMuted = !player.IsMuted;
                break;
            case VirtualKey.N:
                _ = ViewModel.PlayNext();
                break;
            default:
                return;
        }
        e.Handled = true;
    }
}
