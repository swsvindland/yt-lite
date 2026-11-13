namespace YtLite;

/// <summary>
/// The Google OAuth client ("Desktop app" type) compiled in by
/// scripts/build-windows.ps1, which writes Secrets.cs (gitignored) from the
/// environment or an existing config.toml. Without one, the core reads
/// <c>[google]</c> from %LOCALAPPDATA%\yt-lite\config.toml.
/// </summary>
internal static partial class Secrets
{
    static partial void Load(ref string clientId, ref string clientSecret);

    public static (string Id, string Secret) Google()
    {
        string id = "", secret = "";
        Load(ref id, ref secret);
        return (id, secret);
    }
}
