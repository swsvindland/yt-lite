using System.ComponentModel;
using System.Windows.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using YtLite.Interop;
using YtLite.ViewModels;

namespace YtLite.Controls;

public sealed partial class VideoGrid : UserControl
{
    /// <summary>Cards are at least this wide; the rest of the row is shared out.</summary>
    private const double MinCardWidth = 240;
    private const double ColumnGap = 18;
    /// <summary>Title (two lines), channel and age under the thumbnail.</summary>
    private const double CardTextHeight = 92;
    /// <summary>Narrower than this, the details pane would crowd the grid: clicking plays instead.</summary>
    private const double PaneMinWidth = 900;
    /// <summary>How close to the end counts as "near the end" (load the next page).</summary>
    private const double NearEndDistance = 900;

    public static readonly DependencyProperty ViewModelProperty = DependencyProperty.Register(
        nameof(ViewModel), typeof(VideoListViewModel), typeof(VideoGrid),
        new PropertyMetadata(null, (d, e) => ((VideoGrid)d).OnViewModelChanged(e.OldValue as VideoListViewModel, e.NewValue as VideoListViewModel)));

    public static readonly DependencyProperty EmptyActionProperty =
        DependencyProperty.Register(nameof(EmptyAction), typeof(object), typeof(VideoGrid), new PropertyMetadata(null));

    private bool _narrow;
    private bool _syncingSelection;

    public VideoGrid()
    {
        InitializeComponent();
        // Enter plays; the grid may have handled it already (selection).
        Videos.AddHandler(KeyDownEvent, new KeyEventHandler(OnVideosKeyDown), handledEventsToo: true);
        Loaded += (_, _) =>
        {
            if (Videos.ScrollView is { } scroll)
            {
                scroll.ViewChanged += OnScrolled;
            }
        };
    }

    /// <summary>Scrolled near the end (a channel loads its next page).</summary>
    public event EventHandler? NearEnd;

    public VideoListViewModel? ViewModel
    {
        get => (VideoListViewModel?)GetValue(ViewModelProperty);
        set => SetValue(ViewModelProperty, value);
    }

    /// <summary>Shown under the empty state's message.</summary>
    public object? EmptyAction
    {
        get => GetValue(EmptyActionProperty);
        set => SetValue(EmptyActionProperty, value);
    }

    private void OnViewModelChanged(VideoListViewModel? old, VideoListViewModel? vm)
    {
        if (old is not null)
        {
            old.PropertyChanged -= OnViewModelPropertyChanged;
        }
        if (vm is not null)
        {
            vm.PropertyChanged += OnViewModelPropertyChanged;
        }
        UpdatePane();
    }

    private void OnViewModelPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName is nameof(VideoListViewModel.HasSelection) or nameof(VideoListViewModel.Selected) or "")
        {
            if (ViewModel?.Selected is null && !_syncingSelection)
            {
                Videos.DeselectAll();
            }
            UpdatePane();
        }
    }

    private void UpdatePane() =>
        DetailsPane.Visibility = ViewModel?.HasSelection == true && !_narrow ? Visibility.Visible : Visibility.Collapsed;

    private void OnSelectionChanged(ItemsView sender, ItemsViewSelectionChangedEventArgs args)
    {
        // A reload clears the grid's selection; the details pane stays on its video.
        if (ViewModel is not { } vm || sender.SelectedItem is not VideoItem item)
        {
            return;
        }
        if (_narrow)
        {
            sender.DeselectAll();
            vm.PlayItemCommand.Execute(item);
            return;
        }
        _syncingSelection = true;
        vm.Selected = item;
        _syncingSelection = false;
    }

    private void OnCardDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: VideoItem item })
        {
            ViewModel?.PlayItemCommand.Execute(item);
            e.Handled = true;
        }
    }

    private void OnVideosKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter && Videos.SelectedItem is VideoItem item)
        {
            ViewModel?.PlayItemCommand.Execute(item);
            e.Handled = true;
        }
    }

    private void OnCardContextRequested(UIElement sender, ContextRequestedEventArgs e)
    {
        if (ViewModel is not { } vm || (sender as FrameworkElement)?.DataContext is not VideoItem item)
        {
            return;
        }
        var menu = BuildMenu(vm, item);
        var options = new FlyoutShowOptions();
        if (e.TryGetPosition(sender, out var point))
        {
            options.Position = point;
        }
        menu.ShowAt(sender, options);
        e.Handled = true;
    }

    private static MenuFlyout BuildMenu(VideoListViewModel vm, VideoItem item)
    {
        var v = item.Video;
        var menu = new MenuFlyout();
        void Add(string text, string glyph, ICommand command)
        {
            menu.Items.Add(new MenuFlyoutItem
            {
                Text = text,
                Icon = new FontIcon { Glyph = glyph },
                Command = command,
                CommandParameter = item,
            });
        }
        var resume = VideoText.ResumeSeconds(v);
        Add(resume is double r ? $"Resume at {VideoText.Clock(r)}" : "Play", "\uE768", vm.PlayItemCommand);
        if (resume is not null)
        {
            Add("Start over", "\uE72C", vm.StartOverItemCommand);
        }
        Add("Listen", "\uE7F6", vm.ListenItemCommand);
        menu.Items.Add(new MenuFlyoutSeparator());
        Add(v.Watched ? "Mark as unwatched" : "Mark as watched", "\uE890", vm.ToggleWatchedItemCommand);
        Add(v.Offline switch
        {
            Offline.Queued => "Cancel download",
            Offline.Saved or Offline.Smart => "Remove download",
            Offline.Failed => "Retry download",
            _ => "Download",
        }, "\uE896", vm.ToggleDownloadItemCommand);
        if (vm is HistoryViewModel history)
        {
            Add("Remove from history", "\uE74D", history.RemoveCommand);
        }
        menu.Items.Add(new MenuFlyoutSeparator());
        if (!string.IsNullOrEmpty(v.ChannelId))
        {
            Add("Open channel", "\uE716", vm.OpenChannelItemCommand);
        }
        Add("Copy link", "\uE8C8", vm.CopyLinkItemCommand);
        Add("Open on YouTube", "\uE8A7", vm.OpenInBrowserItemCommand);
        return menu;
    }

    /// <summary>Columns of equal cards that fill the width exactly, thumbnails at 16:9.</summary>
    private void OnVideosSizeChanged(object sender, SizeChangedEventArgs e)
    {
        var narrow = ActualWidth < PaneMinWidth;
        if (narrow != _narrow)
        {
            _narrow = narrow;
            UpdatePane();
        }
        var width = Videos.ActualWidth - Videos.Padding.Left - Videos.Padding.Right - 1;
        if (width <= 0)
        {
            return;
        }
        var columns = Math.Max(1, (int)((width + ColumnGap) / (MinCardWidth + ColumnGap)));
        var cardWidth = Math.Floor((width - ColumnGap * (columns - 1)) / columns);
        var cardHeight = Math.Round(cardWidth * 9 / 16) + CardTextHeight;
        if (Math.Abs(CardLayout.MinItemWidth - cardWidth) > 0.5)
        {
            CardLayout.MinItemWidth = cardWidth;
        }
        if (Math.Abs(CardLayout.MinItemHeight - cardHeight) > 0.5)
        {
            CardLayout.MinItemHeight = cardHeight;
        }
    }

    private void OnScrolled(ScrollView sender, object args)
    {
        if (sender.ExtentHeight > 0 && sender.VerticalOffset + sender.ViewportHeight > sender.ExtentHeight - NearEndDistance)
        {
            NearEnd?.Invoke(this, EventArgs.Empty);
        }
    }
}
