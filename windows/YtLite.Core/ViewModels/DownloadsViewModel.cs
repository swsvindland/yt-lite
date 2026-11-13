using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;
using YtLite.Interop;

namespace YtLite.ViewModels;

/// <summary>Downloads you asked for (waiting, failed, done) and finished smart downloads.</summary>
public sealed partial class DownloadsViewModel : ObservableObject, IRecipient<DownloadsChangedMessage>
{
    private readonly CoreService _app;
    private bool _loading;

    public DownloadsViewModel(CoreService app)
    {
        _app = app;
        WeakReferenceMessenger.Default.Register(this);
    }

    public ObservableCollection<DownloadItem> Items { get; } = [];

    /// <summary>"Saved 1.2 GB · Smart 3.1 GB · 120 GB free".</summary>
    [ObservableProperty] public partial string StorageText { get; set; } = "";

    public bool ShowEmpty => Items.Count == 0;

    public bool HasSmart => Items.Any(i => i.Download.Smart);

    [RelayCommand]
    public async Task LoadAsync()
    {
        if (_loading)
        {
            return;
        }
        _loading = true;
        try
        {
            var (downloads, progress, storage) = await _app.Run(c => (c.Downloads(), c.DownloadProgress(), c.OfflineStorage()));
            Items.Clear();
            foreach (var d in downloads)
            {
                Items.Add(new DownloadItem(d, progress?.VideoId == d.Video.Id ? progress : null));
            }
            var parts = new List<string> { $"Saved {VideoText.Bytes(storage.SavedBytes)}" };
            if (storage.SmartBytes > 0)
            {
                parts.Add($"Smart {VideoText.Bytes(storage.SmartBytes)}");
            }
            if (storage.FreeBytes is ulong free)
            {
                parts.Add($"{VideoText.Bytes(free)} free");
            }
            StorageText = string.Join(" · ", parts);
        }
        catch (Exception e)
        {
            _app.Report(e);
        }
        finally
        {
            _loading = false;
        }
        OnPropertyChanged(nameof(ShowEmpty));
        OnPropertyChanged(nameof(HasSmart));
    }

    [RelayCommand]
    private Task Remove(DownloadItem? item) => item is null ? Task.CompletedTask : _app.RemoveDownloadAsync(item.Download.Video.Id);

    [RelayCommand]
    private Task Retry(DownloadItem? item) =>
        item is null ? Task.CompletedTask : _app.DownloadAsync(item.Download.Video, item.Download.AudioOnly);

    [RelayCommand]
    private Task Play(DownloadItem? item) =>
        item is null ? Task.CompletedTask : AppServices.Watch.PlayAsync(item.Download.Video, item.Download.AudioOnly ? true : null, false, []);

    [RelayCommand]
    private Task ClearSmart() => _app.Run(c => c.ClearSmartDownloads());

    public async void Receive(DownloadsChangedMessage message)
    {
        if (!message.ProgressOnly)
        {
            await LoadAsync();
            return;
        }
        // Just the bytes of the one downloading.
        try
        {
            var progress = await _app.Run(c => c.DownloadProgress());
            if (progress is null)
            {
                return;
            }
            foreach (var item in Items)
            {
                if (item.Download.Video.Id == progress.VideoId)
                {
                    item.Progress = progress;
                }
            }
        }
        catch (Exception e)
        {
            System.Diagnostics.Debug.WriteLine($"download progress: {VideoText.Describe(e)}");
        }
    }
}

public sealed partial class DownloadItem(Download download, DownloadProgress? progress) : ObservableObject
{
    public Download Download { get; } = download;

    [ObservableProperty] public partial DownloadProgress? Progress { get; set; } = progress;

    public VideoItem Video { get; } = new(download.Video);

    public string Title => Download.Video.Title;

    public string Channel => Download.Video.Channel;

    public string Thumbnail => VideoText.ThumbnailUrl(Download.Video.Id);

    public bool IsDownloading => Progress is not null || Download.State == DownloadState.Downloading;

    public bool IsFailed => Download.State == DownloadState.Failed;

    public bool IsDone => Download.State == DownloadState.Done;

    public bool IsIndeterminate => IsDownloading && (Progress?.TotalBytes ?? Download.Bytes) == 0;

    public double Percent
    {
        get
        {
            var total = Progress?.TotalBytes ?? Download.Bytes;
            var done = Progress?.DoneBytes ?? Download.DoneBytes;
            return total > 0 ? Math.Min(100, done * 100.0 / total) : 0;
        }
    }

    /// <summary>"Waiting", "Downloading · 120 MB of 350 MB", "Failed: …", "350 MB · audio only".</summary>
    public string StateText
    {
        get
        {
            var kind = Download.AudioOnly ? " · audio only" : "";
            if (IsDownloading)
            {
                var total = Progress?.TotalBytes ?? Download.Bytes;
                var done = Progress?.DoneBytes ?? Download.DoneBytes;
                return total > 0 ? $"Downloading · {VideoText.Bytes(done)} of {VideoText.Bytes(total)}{kind}" : $"Downloading{kind}";
            }
            return Download.State switch
            {
                DownloadState.Failed => $"Failed: {Download.Error ?? "unknown error"}",
                DownloadState.Done => $"{VideoText.Bytes(Download.Bytes)}{(Download.Smart ? " · smart download" : "")}{kind}",
                _ => $"Waiting{kind}",
            };
        }
    }

    partial void OnProgressChanged(DownloadProgress? value) => OnPropertyChanged(string.Empty);
}
