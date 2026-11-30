using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>
/// A grid of videos with a details pane for the selected one. Lists keep
/// themselves current: when watched state or progress change anywhere, they
/// re-read their videos (<see cref="OnListsChangedAsync"/>).
/// </summary>
public abstract partial class VideoListViewModel : ObservableObject, IRecipient<ListsChangedMessage>
{
    protected VideoListViewModel(CoreService app)
    {
        App = app;
        Details = new VideoDetailsViewModel(app) { DebounceSelection = true };
        WeakReferenceMessenger.Default.Register<ListsChangedMessage>(this);
    }

    protected CoreService App { get; }

    public ObservableCollection<VideoItem> Items { get; } = [];

    public VideoDetailsViewModel Details { get; }

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(ShowEmpty), nameof(ShowSpinner))]
    public partial bool IsLoading { get; set; }

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(ShowEmpty), nameof(EmptyTitle), nameof(EmptyMessage), nameof(EmptyGlyph))]
    public partial string? Failure { get; set; }

    /// <summary>The video in the details pane; kept across reloads.</summary>
    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(HasSelection))]
    public partial VideoItem? Selected { get; set; }

    public bool HasSelection => Selected is not null;

    public bool ShowEmpty => Items.Count == 0 && !IsLoading;

    /// <summary>The big spinner, for a first load (refreshes keep the list).</summary>
    public bool ShowSpinner => Items.Count == 0 && IsLoading;

    public virtual string EmptyGlyph => Failure is null ? "\uE714" : "\uE7BA"; // Video, Warning

    public virtual string EmptyTitle => Failure is null ? "No videos yet" : "Couldn't load";

    public virtual string EmptyMessage => Failure ?? "";

    /// <summary>History shows when you watched instead of when it was published.</summary>
    protected virtual bool ShowWatchedTime => false;

    partial void OnSelectedChanged(VideoItem? value)
    {
        Details.UpNext = After(value);
        Details.Video = value?.Video;
    }

    /// <summary>Plays at once (double-click, Enter), with the rest of the list up next.</summary>
    [RelayCommand]
    private Task PlayItem(VideoItem? item) =>
        item is null ? Task.CompletedTask : AppServices.Watch.PlayAsync(item.Video, null, false, After(item));

    [RelayCommand]
    private void CloseDetails() => Selected = null;

    // A card's context menu.

    [RelayCommand]
    private Task StartOverItem(VideoItem? item) =>
        item is null ? Task.CompletedTask : AppServices.Watch.PlayAsync(item.Video, null, true, After(item));

    [RelayCommand]
    private Task ListenItem(VideoItem? item) =>
        item is null ? Task.CompletedTask : AppServices.Watch.PlayAsync(item.Video, true, false, After(item));

    [RelayCommand]
    private Task ToggleWatchedItem(VideoItem? item) =>
        item is null ? Task.CompletedTask : App.SetWatchedAsync(item.Video, !item.Video.Watched);

    [RelayCommand]
    private Task ToggleDownloadItem(VideoItem? item) => item?.Video switch
    {
        null => Task.CompletedTask,
        { Offline: Offline.Queued or Offline.Saved or Offline.Smart } v => App.RemoveDownloadAsync(v.Id),
        var v => App.DownloadAsync(v, App.Settings.AudioOnly),
    };

    [RelayCommand]
    private void OpenChannelItem(VideoItem? item)
    {
        if (item?.Video is { ChannelId.Length: > 0 } v)
        {
            AppServices.Host.ShowChannel(v.ChannelId, v.Channel);
        }
    }

    [RelayCommand]
    private void CopyLinkItem(VideoItem? item)
    {
        if (item is not null)
        {
            AppServices.Host.CopyText(VideoText.WatchUrl(item.Id));
        }
    }

    [RelayCommand]
    private Task OpenInBrowserItem(VideoItem? item) =>
        item is null ? Task.CompletedTask : AppServices.Host.LaunchAsync(VideoText.WatchUrl(item.Id));

    /// <summary>The videos after <paramref name="item"/>, to play next.</summary>
    protected IReadOnlyList<Video> After(VideoItem? item)
    {
        if (item is null)
        {
            return [];
        }
        var index = Items.IndexOf(item);
        return index < 0 ? [] : Items.Skip(index + 1).Take(25).Select(i => i.Video).ToList();
    }

    /// <summary>
    /// Shows <paramref name="videos"/>, reusing the cards already there when
    /// the list is the same or grew at the end (scroll position stays put).
    /// </summary>
    protected void SetVideos(IReadOnlyList<Video> videos)
    {
        var sameStart = Items.Count <= videos.Count;
        for (var i = 0; sameStart && i < Items.Count; i++)
        {
            sameStart = Items[i].Id == videos[i].Id;
        }
        if (sameStart)
        {
            for (var i = 0; i < Items.Count; i++)
            {
                if (!Equals(Items[i].Video, videos[i]))
                {
                    Items[i].Video = videos[i];
                }
            }
            foreach (var v in videos.Skip(Items.Count))
            {
                Items.Add(new VideoItem(v, ShowWatchedTime));
            }
        }
        else
        {
            Items.Clear();
            foreach (var v in videos)
            {
                Items.Add(new VideoItem(v, ShowWatchedTime));
            }
        }
        if (Selected is { } selected)
        {
            var fresh = Items.FirstOrDefault(i => i.Id == selected.Id);
            if (fresh is not null && fresh != selected)
            {
                Selected = fresh;
            }
            else
            {
                Details.Video = (fresh ?? selected).Video;
            }
        }
        OnPropertyChanged(nameof(ShowEmpty));
        OnPropertyChanged(nameof(ShowSpinner));
    }

    public void Receive(ListsChangedMessage message) => _ = OnListsChangedAsync();

    /// <summary>Re-reads the videos shown (watched, progress, downloads), same order.</summary>
    protected virtual async Task OnListsChangedAsync()
    {
        if (Items.Count == 0)
        {
            return;
        }
        try
        {
            var ids = Items.Select(i => i.Id).ToArray();
            var fresh = await App.Run(c => c.VideosById(ids));
            var byId = fresh.GroupBy(v => v.Id).ToDictionary(g => g.Key, g => g.First());
            SetVideos(Items.Select(i => byId.GetValueOrDefault(i.Id) ?? i.Video).ToList());
        }
        catch (Exception e)
        {
            System.Diagnostics.Debug.WriteLine($"refreshing a list: {VideoText.Describe(e)}");
        }
    }
}
