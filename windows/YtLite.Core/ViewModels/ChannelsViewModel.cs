using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using CommunityToolkit.Mvvm.Messaging;

namespace YtLite.ViewModels;

/// <summary>
/// The channels you subscribe to, by name. They're yt-lite's: signed in,
/// each Subscriptions refresh merges in YouTube's list, but subscribing and
/// unsubscribing here never changes your YouTube account.
/// </summary>
public sealed partial class ChannelsViewModel : ObservableObject, IRecipient<SubscriptionsChangedMessage>
{
    private readonly CoreService _app;

    public ChannelsViewModel(CoreService app)
    {
        _app = app;
        WeakReferenceMessenger.Default.Register(this);
    }

    public ObservableCollection<ChannelItem> Channels { get; } = [];

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(ShowEmpty))]
    public partial bool IsLoading { get; set; }

    [ObservableProperty] public partial string? Failure { get; set; }

    public bool ShowEmpty => Channels.Count == 0 && !IsLoading;

    public string CountText => Channels.Count == 1 ? "1 channel" : $"{Channels.Count} channels";

    [RelayCommand]
    public async Task LoadAsync()
    {
        IsLoading = true;
        try
        {
            var list = await _app.Run(c => c.Subscriptions());
            Channels.Clear();
            foreach (var c in list)
            {
                Channels.Add(new ChannelItem(c));
            }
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
        OnPropertyChanged(nameof(ShowEmpty));
        OnPropertyChanged(nameof(CountText));
    }

    [RelayCommand]
    private void Open(ChannelItem? item)
    {
        if (item is not null)
        {
            AppServices.Host.ShowChannel(item.Id, item.Title);
        }
    }

    [RelayCommand]
    private Task Unsubscribe(ChannelItem? item) =>
        item is null ? Task.CompletedTask : _app.SetSubscribedAsync(item.Channel, false);

    public void Receive(SubscriptionsChangedMessage message) => _ = LoadAsync();
}
