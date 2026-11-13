using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;

namespace YtLite;

/// <summary>Small functions for x:Bind.</summary>
public static class Ui
{
    /// <summary>A thumbnail, decoded at card size.</summary>
    public static ImageSource? Image(string? url) => Bitmap(url, 360);

    /// <summary>For the details pane and the player's poster.</summary>
    public static ImageSource? LargeImage(string? url) => Bitmap(url, 720);

    public static ImageSource? Avatar(string? url) => Bitmap(url, 96);

    public static Visibility Show(bool value) => value ? Visibility.Visible : Visibility.Collapsed;

    public static Visibility Hide(bool value) => value ? Visibility.Collapsed : Visibility.Visible;

    public static Visibility ShowText(string? value) => string.IsNullOrEmpty(value) ? Visibility.Collapsed : Visibility.Visible;

    public static bool HasText(string? value) => !string.IsNullOrEmpty(value);

    public static bool Not(bool value) => !value;

    /// <summary>0–100 to the 0–1 of a ScaleTransform.</summary>
    public static double Fraction(double percent) => Math.Clamp(percent / 100, 0, 1);

    private static BitmapImage? Bitmap(string? url, int width)
    {
        if (string.IsNullOrEmpty(url) || !Uri.TryCreate(url, UriKind.Absolute, out var uri))
        {
            return null;
        }
        return new BitmapImage(uri) { DecodePixelWidth = width, DecodePixelType = DecodePixelType.Logical };
    }
}
