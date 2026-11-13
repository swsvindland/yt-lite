using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using YtLite.Interop;

namespace YtLite.ViewModels;

public sealed partial class SettingsViewModel : ObservableObject
{
    public static IReadOnlyList<int> Qualities { get; } = [720, 1080, 1440, 2160];

    public static IReadOnlyList<string> QualityLabels { get; } = ["720p", "1080p", "1440p", "4K"];

    /// <summary>Downloads are H.264, which tops out at 1080p.</summary>
    public static IReadOnlyList<int> DownloadQualities { get; } = [480, 720, 1080];

    public static IReadOnlyList<string> DownloadQualityLabels { get; } = ["480p", "720p", "1080p"];

    public static IReadOnlyList<int> SmartSizes { get; } = [2, 5, 10, 20, 50];

    public static IReadOnlyList<string> SmartSizeLabels { get; } = ["2 GB", "5 GB", "10 GB", "20 GB", "50 GB"];

    public SettingsViewModel(CoreService app)
    {
        App = app;
        App.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(CoreService.SignedIn) or nameof(CoreService.SigningIn) or nameof(CoreService.CredentialProblem))
            {
                OnPropertyChanged(string.Empty);
            }
        };
    }

    public CoreService App { get; }

    public AppSettings Settings => App.Settings;

    public bool SignedIn => App.SignedIn;

    public bool SigningIn => App.SigningIn;

    public bool CanSignIn => App.HasGoogleClient && !App.SignedIn && !App.SigningIn;

    public bool NoGoogleClient => !App.HasGoogleClient;

    public string AccountText => App.SignedIn
        ? "Signed in. Subscriptions refreshes merge in the channels you follow on YouTube."
        : App.SigningIn ? "Waiting for Google in your browser…" : "Not signed in.";

    public string? CredentialProblem => App.CredentialProblem is { } p ? $"{CredentialStore} unavailable: {p}" : null;

    public bool HasCredentialProblem => App.CredentialProblem is not null;

    public string CredentialStore => SafeCall(YtLiteFfiMethods.CredentialStoreName, "the credential store");

    public string ConfigFile => App.Paths.ConfigFile;

    public string DataFolder => App.Paths.Root;

    public string LogFile => App.Paths.LogFile;

    public string Version => typeof(SettingsViewModel).Assembly.GetName().Version?.ToString(3) ?? "";

    public int MaxHeightIndex
    {
        get => IndexOf(Qualities, Settings.MaxHeight, 1);
        set => Settings.MaxHeight = Qualities[Math.Clamp(value, 0, Qualities.Count - 1)];
    }

    public int DownloadQualityIndex
    {
        get => IndexOf(DownloadQualities, Settings.DownloadQuality, 1);
        set => Settings.DownloadQuality = DownloadQualities[Math.Clamp(value, 0, DownloadQualities.Count - 1)];
    }

    public int SmartSizeIndex
    {
        get => IndexOf(SmartSizes, Settings.SmartGigabytes, 1);
        set => Settings.SmartGigabytes = SmartSizes[Math.Clamp(value, 0, SmartSizes.Count - 1)];
    }

    [RelayCommand]
    private Task SignIn() => AppServices.SignInAsync();

    [RelayCommand]
    private void CancelSignIn() => App.CancelSignIn();

    [RelayCommand]
    private Task SignOut() => App.SignOutAsync();

    [RelayCommand]
    private Task OpenDataFolder() => AppServices.Host.LaunchAsync(App.Paths.Root);

    [RelayCommand]
    private Task OpenLog() => File.Exists(LogFile) ? AppServices.Host.LaunchAsync(LogFile) : Task.CompletedTask;

    private static int IndexOf(IReadOnlyList<int> list, int value, int fallback)
    {
        for (var i = 0; i < list.Count; i++)
        {
            if (list[i] == value)
            {
                return i;
            }
        }
        return fallback;
    }

    private static string SafeCall(Func<string> f, string fallback)
    {
        try
        {
            return f();
        }
        catch (Exception)
        {
            return fallback;
        }
    }
}
