package local.ytlite.core

import android.app.Application
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.util.Log
import androidx.browser.customtabs.CustomTabsIntent
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import local.ytlite.BuildConfig
import local.ytlite.downloads.Downloads
import local.ytlite.playback.PlayerConnection
import uniffi.yt_lite_ffi.Channel
import uniffi.yt_lite_ffi.ChannelPage
import uniffi.yt_lite_ffi.ChannelVideos
import uniffi.yt_lite_ffi.Download
import uniffi.yt_lite_ffi.DownloadListener
import uniffi.yt_lite_ffi.DownloadProgress
import uniffi.yt_lite_ffi.Feed
import uniffi.yt_lite_ffi.FfiException
import uniffi.yt_lite_ffi.OfflineStorage
import uniffi.yt_lite_ffi.Playable
import uniffi.yt_lite_ffi.SignIn
import uniffi.yt_lite_ffi.Video
import uniffi.yt_lite_ffi.VideoInfo
import uniffi.yt_lite_ffi.YtLite

/**
 * Owns the Rust core (`YtLite`). Every core call blocks (network or SQLite),
 * so they run on Dispatchers.IO via [io]. Shared by the UI and
 * PlaybackService (Android Auto), like the iOS app's AppModel.
 */
class AppModel(private val app: Application) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val settingsStore = SettingsStore(app)

    val core: YtLite?
    /** Set if the core couldn't start. */
    val startupError: String?

    val settings: StateFlow<Settings> =
        settingsStore.settings.stateIn(scope, SharingStarted.Eagerly, Settings())

    private val _signedIn = MutableStateFlow(false)
    val signedIn = _signedIn.asStateFlow()
    private val _signingIn = MutableStateFlow(false)
    val signingIn = _signingIn.asStateFlow()
    /** Set if secure storage can't hold the sign-in token. */
    private val _credentialProblem = MutableStateFlow<String?>(null)
    val credentialProblem = _credentialProblem.asStateFlow()
    private var pendingSignIn: SignIn? = null

    private val _resolving = MutableStateFlow(false)
    val resolving = _resolving.asStateFlow()

    /** Bumped when watched state or progress changes so lists reload. */
    private val _libraryVersion = MutableStateFlow(0)
    val libraryVersion = _libraryVersion.asStateFlow()

    /** MainActivity is on screen (started). */
    private val visible = MutableStateFlow(false)

    /**
     * [libraryVersion] while the app is on screen. The phone's lists reload on
     * this rather than on every pause and progress save while you listen with
     * the screen off; coming back reloads once if anything changed.
     */
    val visibleLibraryVersion: Flow<Int> =
        combine(_libraryVersion, visible) { version, visible -> version.takeIf { visible } }
            .filterNotNull()
            .distinctUntilChanged()

    /** Errors for the snackbar. */
    private val _messages = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val messages = _messages.asSharedFlow()

    /** The UI's connection to PlaybackService (created on first use). */
    val player: PlayerConnection by lazy { PlayerConnection(app) { _messages.tryEmit(it) } }

    /** Bumped when you subscribe to or unsubscribe from a channel. */
    private val _subscriptionsVersion = MutableStateFlow(0)
    val subscriptionsVersion = _subscriptionsVersion.asStateFlow()

    /** Bumped when downloads come, go, finish or fail (not on progress). */
    private val _downloadsVersion = MutableStateFlow(0)
    val downloadsVersion = _downloadsVersion.asStateFlow()

    /** The download in progress. */
    private val _downloadProgress = MutableStateFlow<DownloadProgress?>(null)
    val downloadProgress = _downloadProgress.asStateFlow()

    /** A download was asked for: the UI asks to show its notification. */
    private val _downloadRequested = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    val downloadRequested = _downloadRequested.asSharedFlow()

    /** When each feed was last refreshed from YouTube (elapsed realtime, ms). */
    private val refreshedAt = java.util.concurrent.ConcurrentHashMap<Feed, Long>()

    init {
        var core: YtLite? = null
        var error: String? = null
        try {
            val root = File(app.filesDir, "yt-lite").apply { mkdirs() }
            core = YtLite(root.path, BuildConfig.GOOGLE_CLIENT_ID, BuildConfig.GOOGLE_CLIENT_SECRET)
        } catch (e: Exception) {
            error = "Couldn't start: ${describe(e)}"
            Log.e(TAG, "starting the core", e)
        }
        this.core = core
        startupError = error
        scope.launch { checkSignIn() }
        core?.setDownloadListener(object : DownloadListener {
            override fun downloadsChanged(progressOnly: Boolean) {
                scope.launch {
                    _downloadProgress.value = io { core.downloadProgress() }
                    if (!progressOnly) {
                        _downloadsVersion.update { it + 1 }
                        // Cards show what's downloaded.
                        _libraryVersion.update { it + 1 }
                    }
                }
            }
        })
        // Smart downloads follow the setting; WorkManager keeps the schedule.
        scope.launch {
            settingsStore.settings.map { it.smartDownloads }.distinctUntilChanged().collect { enabled ->
                Downloads.scheduleSmart(app, enabled)
                if (!enabled && core != null) runCatching { io { core.clearSmartDownloads() } }
            }
        }
        scope.launch { resumeDownloads() }
        // The core leaves mass-produced channels out of For you, Explore and
        // Search when the setting says so; lists reload when it changes.
        scope.launch {
            settingsStore.settings.map { it.hideLowEffort }.distinctUntilChanged().collect { hide ->
                core?.setHideLowEffort(hide)
                _libraryVersion.update { it + 1 }
            }
        }
    }

    val hasGoogleClient: Boolean get() = core?.hasGoogleClient() ?: false
    val exploreTopics: List<String> by lazy { core?.exploreTopics() ?: emptyList() }

    fun setVisible(visible: Boolean) {
        this.visible.value = visible
    }

    fun updateSettings(change: (Settings) -> Settings) {
        scope.launch { settingsStore.update(change) }
    }

    /** The settings as stored (`settings` starts with the defaults until they load). */
    suspend fun storedSettings(): Settings = settingsStore.settings.first()

    suspend fun checkSignIn() {
        val core = core ?: return
        if (_signingIn.value) return
        _signedIn.value = io { core.isSignedIn() }
        _credentialProblem.value = io { core.credentialStoreProblem() }
    }

    // Feeds

    suspend fun videos(feed: Feed, hideWatched: Boolean = settings.value.hideWatched): List<Video> =
        core?.let { core -> io { core.videos(feed, hideWatched) } } ?: emptyList()

    /** Fetches from YouTube unless it was done in the last 15 minutes (or `force`). */
    suspend fun refresh(feed: Feed, force: Boolean = true) {
        val core = core ?: return
        val last = refreshedAt[feed]
        if (!force && last != null && now() - last < STALE_AFTER_MS) return
        io { core.refresh(feed) }
        refreshedAt[feed] = now()
    }

    fun isStale(feed: Feed): Boolean = refreshedAt[feed]?.let { now() - it >= STALE_AFTER_MS } ?: true

    suspend fun search(query: String): List<Video> =
        core?.let { core -> io { core.search(query) } } ?: emptyList()

    suspend fun explore(topic: Int): List<Video> =
        core?.let { core -> io { core.explore(topic.toUInt()) } } ?: emptyList()

    /** `videos` with their watched state and progress re-read from the cache,
     *  in the same order (Explore and Search keep their own lists). */
    suspend fun refreshed(videos: List<Video>, feed: Feed): List<Video> {
        if (videos.isEmpty()) return videos
        val fresh = runCatching { videos(feed, hideWatched = false) }.getOrNull() ?: return videos
        val byId = fresh.associateBy { it.id }
        return videos.map { byId[it.id] ?: it }
    }

    /** `ids` as they are now (watched, progress), for lists kept by the UI. */
    suspend fun videosById(ids: List<String>): List<Video>? =
        core?.takeIf { ids.isNotEmpty() }?.let { core -> runCatching { io { core.videosById(ids) } }.getOrNull() }

    /** Videos played or marked watched, most recent first. */
    suspend fun history(): List<Video> = core?.let { core -> io { core.history() } } ?: emptyList()

    // Channels

    /** A channel's header, About panel and newest videos. */
    suspend fun channel(id: String): ChannelPage {
        val core = core ?: throw FfiException.Failed(startupError ?: "the core didn't start")
        return io { core.channel(id) }
    }

    suspend fun channelVideos(channel: Channel, continuation: String): ChannelVideos? =
        core?.let { core -> io { core.channelVideos(channel.id, channel.title, continuation) } }

    suspend fun searchChannels(query: String): List<Channel> =
        core?.let { core -> io { core.searchChannels(query) } } ?: emptyList()

    /** The channels you subscribe to (kept in yt-lite), by name. */
    suspend fun subscriptions(): List<Channel> = core?.let { core -> io { core.subscriptions() } } ?: emptyList()

    /** Subscribes or unsubscribes in yt-lite (never on your YouTube account). */
    fun setSubscribed(channel: Channel, subscribed: Boolean) {
        val core = core ?: return
        scope.launch {
            runCatching { io { if (subscribed) core.subscribe(channel) else core.unsubscribe(channel.id) } }
                .onFailure { _messages.tryEmit(describe(it)) }
            _subscriptionsVersion.update { it + 1 }
        }
    }

    /** Also unmarks it watched and forgets its resume point. */
    fun removeFromHistory(video: Video) {
        val core = core ?: return
        scope.launch {
            runCatching { io { core.removeFromHistory(video.id) } }
                .onFailure { _messages.tryEmit(describe(it)) }
            _libraryVersion.update { it + 1 }
        }
    }

    fun clearHistory() {
        val core = core ?: return
        scope.launch {
            runCatching { io { core.clearHistory() } }
                .onFailure { _messages.tryEmit(describe(it)) }
            _libraryVersion.update { it + 1 }
        }
    }

    /** Also forgets the resume point. */
    fun setWatched(video: Video, watched: Boolean) {
        val core = core ?: return
        scope.launch {
            runCatching { io { core.setWatched(video.id, watched) } }
                .onFailure { _messages.tryEmit(describe(it)) }
            _libraryVersion.update { it + 1 }
        }
    }

    // Playback

    /** `audioOnly: null` uses the Settings default. Resumes where the video
     *  was stopped unless `fromStart`; it counts as watched once it has
     *  played to the end (PlaybackService saves the position). */
    fun play(video: Video, audioOnly: Boolean? = null, fromStart: Boolean = false, startAt: Double? = null) {
        val core = core ?: return
        if (_resolving.value) return
        _resolving.value = true
        val wantAudio = audioOnly ?: settings.value.audioOnly
        scope.launch {
            try {
                val playable = resolve(core, video.id, wantAudio, fromStart)
                player.play(video, if (startAt != null) playable.copy(startSecs = startAt) else playable)
            } catch (e: Exception) {
                _messages.tryEmit(describe(e))
            } finally {
                _resolving.value = false
            }
        }
    }

    /**
     * A timestamp in a video's description: seeks there if this video is
     * playing, or plays it (the picture, not audio only) from there.
     */
    fun seek(video: Video, secs: Double) {
        if (player.nowPlaying.value?.videoId == video.id) {
            player.seekTo(secs)
        } else {
            play(video, audioOnly = false, startAt = secs)
        }
    }

    private val _detailsVideo = MutableStateFlow<Video?>(null)

    /** The Details sheet shows this video (long-press → Details, or the player's ⓘ). */
    val detailsVideo = _detailsVideo.asStateFlow()

    fun showDetails(video: Video?) {
        _detailsVideo.value = video
    }

    /** The open sheet's video as the core has it now (after Mark watched, a download). */
    suspend fun refreshDetails() {
        val core = core ?: return
        val id = _detailsVideo.value?.id ?: return
        val fresh = runCatching { io { core.videosById(listOf(id)) }.firstOrNull() }.getOrNull() ?: return
        _detailsVideo.update { if (it?.id == id) fresh else it }
    }

    /** The player's ⓘ: the video as the core has it now (playing it put it in History). */
    fun showDetails(videoId: String) {
        val core = core ?: return
        scope.launch {
            runCatching { io { core.videosById(listOf(videoId)) }.firstOrNull() }
                .getOrNull()
                ?.let { _detailsVideo.value = it }
        }
    }

    /** Views, likes, estimated dislikes, the date and the description (the core keeps them 10 minutes). */
    suspend fun videoInfo(id: String): VideoInfo {
        val core = core ?: throw FfiException.Failed(startupError ?: "the core didn't start")
        return io { core.videoInfo(id) }
    }

    /** Any usable network, to tell "offline" from "it failed". */
    fun isOnline(): Boolean {
        val connectivity = app.getSystemService(ConnectivityManager::class.java)
        val capabilities = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return false
        return capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
    }

    /** Blocking: for PlaybackService's background threads. */
    fun resolveBlocking(videoId: String, audioOnly: Boolean, fromStart: Boolean = false): Playable {
        val core = core ?: throw FfiException.Failed(startupError ?: "the core didn't start")
        return core.play(videoId, settings.value.maxHeight.toUInt(), audioOnly, fromStart)
            .also { playedNow() }
    }

    private suspend fun resolve(core: YtLite, id: String, audioOnly: Boolean, fromStart: Boolean) =
        io { core.play(id, settings.value.maxHeight.toUInt(), audioOnly, fromStart) }
            .also { playedNow() }

    /** The core marked a video played: History moves it to the top. */
    private fun playedNow() {
        _libraryVersion.update { it + 1 }
    }

    /** Saves a resume point, or marks the video watched once it's finished.
     *  `refresh` reloads the lists so their progress bars catch up. */
    fun saveProgress(videoId: String, positionSecs: Double, durationSecs: Double?, refresh: Boolean) {
        val core = core ?: return
        scope.launch {
            runCatching { io { core.saveProgress(videoId, positionSecs, durationSecs) } }
                .onFailure { Log.w(TAG, "saving progress of $videoId", it) }
            if (refresh) _libraryVersion.update { it + 1 }
        }
    }

    // Downloads

    /** Downloads `video` (at the download quality) to keep offline. */
    fun download(video: Video, audioOnly: Boolean = false) {
        val core = core ?: return
        scope.launch {
            try {
                io { core.download(video.id, settings.value.downloadQuality.toUInt(), audioOnly) }
                _downloadRequested.tryEmit(Unit)
                Downloads.runSaved(app)
            } catch (e: Exception) {
                _messages.tryEmit(describe(e))
            }
        }
    }

    /** Keeps a smart download from being replaced. (Asking for the sound
     *  only keeps whatever it has rather than fetching the picture too.) */
    fun keepDownload(video: Video) = download(video, audioOnly = true)

    /** Deletes a download or cancels it. */
    fun removeDownload(video: Video) {
        val core = core ?: return
        scope.launch {
            runCatching { io { core.removeDownload(video.id) } }
                .onFailure { _messages.tryEmit(describe(it)) }
        }
    }

    suspend fun downloads(): List<Download> = core?.let { core -> io { core.downloads() } } ?: emptyList()

    suspend fun offlineStorage(): OfflineStorage? =
        core?.let { core -> runCatching { io { core.offlineStorage() } }.getOrNull() }

    /** Settings' "Update now": smart downloads at once, on Wi-Fi. */
    fun updateSmartNow() {
        if (!Downloads.updateSmartNow(app)) _messages.tryEmit("Connect to Wi-Fi to update smart downloads.")
    }

    /** Continues downloads you asked for that a stopped run left waiting. */
    private suspend fun resumeDownloads() {
        val core = core ?: return
        if (runCatching { io { core.downloadsWaiting() } }.getOrDefault(0u) > 0u) Downloads.runSaved(app)
    }

    // Account

    /** Opens Google's consent page in a Custom Tab. The core listens on a
     *  loopback port for the redirect, then sends the tab to RETURN_URL,
     *  which brings MainActivity back over it. */
    fun signIn(context: Context) {
        val core = core ?: return
        if (_signingIn.value) return
        _credentialProblem.value?.let {
            _messages.tryEmit("Can't save the sign-in: $it")
            return
        }
        _signingIn.value = true
        scope.launch {
            try {
                val pending = io { core.startSignIn(RETURN_URL) }
                pendingSignIn = pending
                CustomTabsIntent.Builder().setShowTitle(true).build()
                    .launchUrl(context, Uri.parse(pending.url()))
                io { core.finishSignIn(pending) }
                _signedIn.value = true
            } catch (e: FfiException.Failed) {
                if ("cancelled" !in e.reason) _messages.tryEmit(e.reason)
            } catch (e: Exception) {
                _messages.tryEmit(describe(e))
            } finally {
                pendingSignIn = null
                _signingIn.value = false
            }
        }
    }

    fun cancelSignIn() {
        pendingSignIn?.cancel()
    }

    fun signOut() {
        val core = core ?: return
        scope.launch {
            runCatching { io { core.signOut() } }
            _signedIn.value = false
        }
    }

    private fun now() = android.os.SystemClock.elapsedRealtime()

    companion object {
        private const val TAG = "AppModel"
        const val RETURN_URL = "ytlite://signed-in"
        private const val STALE_AFTER_MS = 15 * 60 * 1000L
    }
}

/** Runs blocking core work off the main thread. */
suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) { block() }

/** A readable message for errors from the Rust core. */
fun describe(e: Throwable): String = when (e) {
    is FfiException.NotSignedIn -> "Sign in with Google in Settings to load your subscriptions."
    is FfiException.Failed -> e.reason
    else -> e.message ?: e.javaClass.simpleName
}
