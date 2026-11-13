namespace YtLite;

// Sent with WeakReferenceMessenger.Default, always on the UI thread.

/// <summary>Watched state, progress, history or downloads changed: lists re-read their videos.</summary>
public sealed record ListsChangedMessage;

/// <summary>You subscribed to or unsubscribed from a channel.</summary>
public sealed record SubscriptionsChangedMessage(string ChannelId, bool Subscribed);

/// <summary>Downloads changed; with <c>ProgressOnly</c>, only the one in progress moved on.</summary>
public sealed record DownloadsChangedMessage(bool ProgressOnly);

/// <summary>Signed in or out.</summary>
public sealed record SignedInMessage(bool SignedIn);
