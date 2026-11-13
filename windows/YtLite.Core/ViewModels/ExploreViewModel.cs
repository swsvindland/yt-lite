using CommunityToolkit.Mvvm.Input;

namespace YtLite.ViewModels;

/// <summary>Popular this week, by topic.</summary>
public sealed partial class ExploreViewModel : VideoListViewModel
{
    private int _generation;

    public ExploreViewModel(CoreService app) : base(app)
    {
        Topics = new ChipGroup(app.Core?.ExploreTopics() ?? []);
        Topics.Changed += topic => _ = LoadAsync();
    }

    public ChipGroup Topics { get; }

    public override string EmptyGlyph => Failure is null ? "\uE774" : "\uE7BA"; // Globe, Warning

    public override string EmptyTitle => Failure is null ? "Nothing to explore" : "Couldn't load";

    public override string EmptyMessage => Failure ?? "Refresh to try again.";

    public async Task AppearedAsync()
    {
        if (Items.Count == 0 && !IsLoading)
        {
            await LoadAsync();
        }
    }

    [RelayCommand]
    public async Task LoadAsync()
    {
        // Switching topics quickly: only the latest one's results show.
        var generation = ++_generation;
        var topic = (uint)Topics.SelectedIndex;
        IsLoading = true;
        try
        {
            var videos = await App.Run(c => c.Explore(topic));
            if (generation != _generation)
            {
                return;
            }
            SetVideos(videos);
            Failure = null;
        }
        catch (Exception e)
        {
            if (generation == _generation)
            {
                Failure = VideoText.Describe(e);
            }
        }
        finally
        {
            if (generation == _generation)
            {
                IsLoading = false;
            }
        }
    }
}
