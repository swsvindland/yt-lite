using CommunityToolkit.Mvvm.Input;

namespace YtLite.ViewModels;

/// <summary>Videos played or marked watched, most recent first.</summary>
public sealed partial class HistoryViewModel(CoreService app) : VideoListViewModel(app)
{
    protected override bool ShowWatchedTime => true;

    public override string EmptyGlyph => Failure is null ? "\uE81C" : "\uE7BA"; // History, Warning

    public override string EmptyTitle => Failure is null ? "No history yet" : "Couldn't load";

    public override string EmptyMessage => Failure ?? "Videos you play or mark as watched show up here.";

    public bool HasItems => Items.Count > 0;

    public Task AppearedAsync() => ReloadAsync();

    [RelayCommand]
    private Task Remove(VideoItem? item) => item is null ? Task.CompletedTask : App.RemoveFromHistoryAsync(item.Video);

    /// <summary>The view asks first.</summary>
    [RelayCommand]
    private async Task Clear()
    {
        Selected = null;
        await App.ClearHistoryAsync();
    }

    // Playing something moves it to the top: re-read the whole list.
    protected override Task OnListsChangedAsync() => ReloadAsync();

    private async Task ReloadAsync()
    {
        IsLoading = Items.Count == 0;
        try
        {
            SetVideos(await App.Run(c => c.History()));
            Failure = null;
        }
        catch (Exception e)
        {
            Failure = VideoText.Describe(e);
        }
        finally
        {
            IsLoading = false;
        }
        OnPropertyChanged(nameof(HasItems));
    }
}
