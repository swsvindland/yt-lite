package local.ytlite.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountCircle
import androidx.compose.material.icons.filled.Explore
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.Subscriptions
import androidx.compose.material.icons.outlined.AccountCircle
import androidx.compose.material.icons.outlined.Explore
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material.icons.outlined.Subscriptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfo
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.window.core.layout.WindowSizeClass
import local.ytlite.core.AppModel
import uniffi.yt_lite_ffi.Feed

enum class Tab(val label: String, val icon: ImageVector, val selectedIcon: ImageVector) {
    Subscriptions("Subs", Icons.Outlined.Subscriptions, Icons.Filled.Subscriptions),
    ForYou("For you", Icons.Outlined.StarOutline, Icons.Filled.Star),
    Explore("Explore", Icons.Outlined.Explore, Icons.Filled.Explore),
    Search("Search", Icons.Outlined.Search, Icons.Filled.Search),
    You("You", Icons.Outlined.AccountCircle, Icons.Filled.AccountCircle),
}

/** Tabs (a bottom bar on phones, a rail on tablets and in landscape), the
 *  pages pushed on each (channels; Back pops them), the audio mini player,
 *  and the full-screen video player over everything. */
@Composable
fun App(model: AppModel) {
    var tab by rememberSaveable { mutableStateOf(Tab.Subscriptions) }
    val pages = remember { mutableStateMapOf<Tab, List<Route>>() }
    fun push(route: Route) {
        pages[tab] = pages[tab].orEmpty() + route
    }
    fun pop() {
        pages[tab] = pages[tab].orEmpty().dropLast(1)
    }
    /** Settings and Downloads, opened from You. */
    var settingsOpen by rememberSaveable { mutableStateOf(false) }
    var downloadsOpen by rememberSaveable { mutableStateOf(false) }
    fun openSettings() {
        tab = Tab.You
        settingsOpen = true
    }
    val snackbar = remember { SnackbarHostState() }
    val nowPlaying by model.player.nowPlaying.collectAsStateWithLifecycle()
    val controller by model.player.controller.collectAsStateWithLifecycle()
    val resolving by model.resolving.collectAsStateWithLifecycle()
    val details by model.detailsVideo.collectAsStateWithLifecycle()

    LaunchedEffect(model) {
        model.startupError?.let { snackbar.showSnackbar(it) }
        model.messages.collect { snackbar.showSnackbar(it) }
    }

    // Downloads show their progress in a notification (Android 13+ asks first).
    val context = LocalContext.current
    val askToNotify = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(model) {
        model.downloadRequested.collect {
            if (Build.VERSION.SDK_INT >= 33 &&
                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
                PackageManager.PERMISSION_GRANTED
            ) {
                askToNotify.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }
    }

    // A rail when the window is wide, or too short to give up height to a bar.
    val sizeClass = currentWindowAdaptiveInfo().windowSizeClass
    val layout = if (
        sizeClass.isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND) ||
        !sizeClass.isHeightAtLeastBreakpoint(WindowSizeClass.HEIGHT_DP_MEDIUM_LOWER_BOUND)
    ) {
        NavigationSuiteType.NavigationRail
    } else {
        NavigationSuiteType.NavigationBar
    }

    NavigationSuiteScaffold(
        layoutType = layout,
        navigationSuiteItems = {
            Tab.entries.forEach { t ->
                item(
                    selected = t == tab,
                    onClick = { tab = t },
                    icon = { Icon(if (t == tab) t.selectedIcon else t.icon, contentDescription = null) },
                    label = { Text(t.label) },
                )
            }
        },
    ) {
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f)) {
                    CompositionLocalProvider(LocalNavigate provides ::push) {
                        when (val page = pages[tab]?.lastOrNull()) {
                            is Route.ChannelPage -> ChannelScreen(model, page, ::pop)
                            Route.Subscriptions -> SubscriptionsListScreen(model, ::pop)
                            null -> when (tab) {
                                Tab.Subscriptions ->
                                    FeedScreen(model, Feed.SUBSCRIPTIONS, "Subscriptions", ::openSettings)
                                Tab.ForYou -> FeedScreen(model, Feed.FOR_YOU, "For you", ::openSettings)
                                Tab.Explore -> ExploreScreen(model)
                                Tab.Search -> SearchScreen(model)
                                Tab.You -> when {
                                    settingsOpen -> SettingsScreen(model) { settingsOpen = false }
                                    downloadsOpen -> DownloadsScreen(model) { downloadsOpen = false }
                                    else -> YouScreen(model, ::openSettings) { downloadsOpen = true }
                                }
                            }
                        }
                    }
                }
                nowPlaying?.takeIf { it.audioOnly }?.let { MiniPlayer(model, it) }
            }
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
            if (resolving) {
                Surface(
                    Modifier.align(Alignment.Center),
                    shape = MaterialTheme.shapes.large,
                    tonalElevation = 6.dp,
                    shadowElevation = 6.dp,
                ) {
                    Row(Modifier.padding(20.dp), verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 3.dp)
                        Text("Opening…", Modifier.padding(start = 16.dp))
                    }
                }
            }
        }
    }

    val video = nowPlaying?.takeIf { !it.audioOnly }
    val c = controller
    if (video != null && c != null) {
        VideoPlayer(c, onClose = model.player::stop, onInfo = { model.showDetails(video.videoId) })
    }
    details?.let { DetailsSheet(model, it) { model.showDetails(null) } }
}
