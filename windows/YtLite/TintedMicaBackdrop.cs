using Microsoft.UI;
using Microsoft.UI.Composition;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;

namespace YtLite;

/// <summary>
/// Mica tinted toward the design's sidebar color (#131316), so the
/// NavigationView pane reads as the canvas's dark surface while still
/// picking up the desktop behind it.
/// </summary>
public sealed class TintedMicaBackdrop : SystemBackdrop
{
    private MicaController? _controller;

    public static bool IsSupported => MicaController.IsSupported();

    protected override void OnTargetConnected(ICompositionSupportsSystemBackdrop connectedTarget, XamlRoot xamlRoot)
    {
        base.OnTargetConnected(connectedTarget, xamlRoot);
        if (!MicaController.IsSupported())
        {
            return;
        }
        _controller = new MicaController
        {
            Kind = MicaKind.Base,
            TintColor = ColorHelper.FromArgb(0xFF, 0x13, 0x13, 0x16),
            TintOpacity = 0.82f,
            LuminosityOpacity = 0.95f,
            FallbackColor = ColorHelper.FromArgb(0xFF, 0x13, 0x13, 0x16),
        };
        var configuration = GetDefaultSystemBackdropConfiguration(connectedTarget, xamlRoot);
        _controller.SetSystemBackdropConfiguration(configuration);
        _controller.AddSystemBackdropTarget(connectedTarget);
    }

    protected override void OnTargetDisconnected(ICompositionSupportsSystemBackdrop disconnectedTarget)
    {
        base.OnTargetDisconnected(disconnectedTarget);
        _controller?.RemoveSystemBackdropTarget(disconnectedTarget);
        _controller?.Dispose();
        _controller = null;
    }
}
