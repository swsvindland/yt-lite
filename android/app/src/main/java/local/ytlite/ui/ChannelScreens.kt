package local.ytlite.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Inbox
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.People
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.RemoveCircleOutline
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import coil3.compose.AsyncImage
import android.icu.text.CompactDecimalFormat
import java.text.DateFormat
import java.text.NumberFormat
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import local.ytlite.core.AppModel
import local.ytlite.core.describe
import local.ytlite.core.relativeTime
import uniffi.yt_lite_ffi.Channel
import uniffi.yt_lite_ffi.Video

/** A page pushed over a tab: a channel, or the channels you subscribe to. */
sealed interface Route {
    data class ChannelPage(val id: String, val title: String) : Route
    data object Subscriptions : Route
}

/** Pushes a page on the current tab (App keeps a stack per tab). */
val LocalNavigate = staticCompositionLocalOf<(Route) -> Unit> { {} }

// A channel's page

class ChannelViewModel(private val model: AppModel, private val id: String) : ViewModel() {
    var channel by mutableStateOf<Channel?>(null)
        private set
    var videos by mutableStateOf(emptyList<Video>())
        private set
    var loading by mutableStateOf(false)
        private set
    var failure by mutableStateOf<String?>(null)
        private set
    private var continuation: String? = null
    private var loadingMore = false

    init {
        load()
        viewModelScope.launch {
            model.visibleLibraryVersion.drop(1).collect {
                model.videosById(videos.map { it.id })?.let { videos = it }
            }
        }
    }

    fun load() {
        loading = true
        viewModelScope.launch {
            try {
                val page = model.channel(id)
                channel = page.channel
                videos = page.videos
                continuation = page.continuation
                failure = null
            } catch (e: Exception) {
                failure = describe(e)
            } finally {
                loading = false
            }
        }
    }

    /** The next page, when the last card shows. */
    fun loadMore() {
        val channel = channel ?: return
        val token = continuation ?: return
        if (loadingMore) return
        loadingMore = true
        viewModelScope.launch {
            // Scrolling to the end again retries.
            runCatching { model.channelVideos(channel, token) }.getOrNull()?.let { more ->
                val known = videos.mapTo(HashSet()) { it.id }
                videos = videos + more.videos.filter { it.id !in known }
                continuation = more.continuation
            }
            loadingMore = false
        }
    }

    fun setSubscribed(subscribed: Boolean) {
        val c = channel ?: return
        channel = c.copy(subscribed = subscribed)
        model.setSubscribed(c, subscribed)
    }
}

/** A channel: who it is, how established, Subscribe, and its videos (newest
 *  first, more as you scroll). */
@Composable
fun ChannelScreen(model: AppModel, route: Route.ChannelPage, onBack: () -> Unit) {
    val vm = viewModel(key = "channel:${route.id}") { ChannelViewModel(model, route.id) }
    BackHandler(onBack = onBack)
    ScreenScaffold(
        vm.channel?.title ?: route.title,
        large = false,
        navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, "Back") } },
    ) { modifier ->
        PullToRefreshBox(isRefreshing = vm.loading && vm.channel != null, onRefresh = vm::load, modifier = modifier) {
            VideoGrid(
                model,
                vm.videos,
                channelId = route.id,
                onReachEnd = vm::loadMore,
                header = {
                    vm.channel?.let { channel ->
                        item(span = { GridItemSpan(maxLineSpan) }) { ChannelHeader(channel, vm::setSubscribed) }
                    }
                },
                empty = {
                    val failure = vm.failure
                    when {
                        vm.loading -> Box(Modifier.fillMaxWidth().padding(top = 96.dp), Alignment.Center) {
                            CircularProgressIndicator()
                        }
                        failure != null -> EmptyState(Icons.Outlined.Warning, "Couldn't load", failure)
                        vm.channel != null -> EmptyState(
                            Icons.Outlined.Inbox,
                            "No videos",
                            "This channel has no videos yet, or only Shorts.",
                        )
                    }
                },
            )
        }
    }
}

@Composable
private fun ChannelHeader(channel: Channel, setSubscribed: (Boolean) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Column(
        Modifier.fillMaxWidth().padding(vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        ChannelAvatar(channel.avatarUrl, 84.dp)
        Text(
            channel.title,
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.Bold,
            textAlign = TextAlign.Center,
        )
        channel.handle?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Text(
            channel.statsText,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        if (channel.subscribed) {
            FilledTonalButton(onClick = { setSubscribed(false) }) {
                Icon(Icons.Outlined.Check, null, Modifier.size(18.dp))
                Text("Subscribed", Modifier.padding(start = 8.dp))
            }
        } else {
            Button(onClick = { setSubscribed(true) }) { Text("Subscribe") }
        }
        if (channel.lowEffort) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .background(Warning.copy(alpha = 0.12f), RoundedCornerShape(12.dp))
                    .padding(12.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Icon(Icons.Outlined.Warning, null, tint = Warning, modifier = Modifier.size(20.dp))
                Text(channel.lowEffortExplanation, style = MaterialTheme.typography.bodySmall, color = Warning)
            }
        }
        channel.description?.let {
            Text(
                it,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = if (expanded) Int.MAX_VALUE else 3,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.fillMaxWidth().clickable { expanded = !expanded },
            )
        }
    }
}

private val Warning = Color(0xFFF59E0B)

/** A round channel picture (a person symbol without one). */
@Composable
fun ChannelAvatar(url: String?, size: Dp) {
    Box(
        Modifier.size(size).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceVariant),
        contentAlignment = Alignment.Center,
    ) {
        if (url == null) {
            Icon(Icons.Outlined.Person, null, Modifier.size(size * 0.5f), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            AsyncImage(model = url, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        }
    }
}

/** A channel in a list: picture, name, handle and subscribers, and whether
 *  you subscribe or it looks mass-produced. */
@Composable
fun ChannelListRow(channel: Channel, modifier: Modifier = Modifier, trailing: @Composable () -> Unit = {}) {
    ListItem(
        headlineContent = { Text(channel.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = channel.detailText.takeIf { it.isNotEmpty() }?.let { { Text(it, maxLines = 1) } },
        leadingContent = { ChannelAvatar(channel.avatarUrl, 48.dp) },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (channel.lowEffort) Icon(Icons.Outlined.Warning, "Looks mass-produced", tint = Warning)
                if (channel.subscribed) {
                    Icon(Icons.Filled.CheckCircle, "Subscribed", tint = MaterialTheme.colorScheme.primary)
                }
                trailing()
            }
        },
        modifier = modifier,
    )
}

// The channels you subscribe to

class SubscriptionsListViewModel(private val model: AppModel) : ViewModel() {
    var channels by mutableStateOf(emptyList<Channel>())
        private set
    var loaded by mutableStateOf(false)
        private set

    init {
        viewModelScope.launch {
            model.subscriptionsVersion.collect {
                runCatching { model.subscriptions() }.onSuccess { channels = it }
                loaded = true
            }
        }
    }

    fun unsubscribe(channel: Channel) {
        channels = channels.filter { it.id != channel.id }
        model.setSubscribed(channel, false)
    }
}

/** Open a channel, or unsubscribe from its menu. */
@Composable
fun SubscriptionsListScreen(model: AppModel, onBack: () -> Unit) {
    val vm = viewModel { SubscriptionsListViewModel(model) }
    val signedIn by model.signedIn.collectAsStateWithLifecycle()
    val navigate = LocalNavigate.current
    BackHandler(onBack = onBack)
    ScreenScaffold(
        "Channels",
        navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, "Back") } },
    ) { modifier ->
        if (vm.loaded && vm.channels.isEmpty()) {
            Box(modifier) {
                EmptyState(
                    Icons.Outlined.People,
                    "No subscriptions",
                    "Find channels in Search, or long-press a video and go to its channel, then subscribe.",
                )
            }
            return@ScreenScaffold
        }
        LazyColumn(modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
            items(vm.channels, key = { it.id }) { channel ->
                var menu by remember { mutableStateOf(false) }
                ChannelListRow(
                    channel,
                    Modifier.clickable { navigate(Route.ChannelPage(channel.id, channel.title)) },
                ) {
                    Box {
                        IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "More") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            MenuItem("Unsubscribe", Icons.Outlined.RemoveCircleOutline) {
                                menu = false
                                vm.unsubscribe(channel)
                            }
                        }
                    }
                }
            }
            item {
                Text(
                    if (signedIn) {
                        "Your subscriptions are kept in yt-lite. Channels you subscribe to on YouTube are added " +
                            "when Subscriptions refreshes; subscribing or unsubscribing here doesn't change your " +
                            "YouTube account."
                    } else {
                        "Your subscriptions are kept in yt-lite, no account needed. Sign in to also bring over " +
                            "the channels you subscribe to on YouTube."
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                )
            }
        }
    }
}

// Text

/** "8.7M subscribers · 247 videos · Joined Mar 2015". */
val Channel.statsText: String
    get() = listOfNotNull(
        subscribers?.let { "${compact(it)} subscriber${if (it == 1uL) "" else "s"}" },
        videoCount?.let { "${NumberFormat.getIntegerInstance().format(it.toLong())} video${if (it == 1uL) "" else "s"}" },
        joined?.let { "Joined ${joinedFormat.format(Date(it * 1000))}" },
    ).joinToString(" · ")

/** "@handle · 8.7M subscribers" (lists). */
val Channel.detailText: String
    get() = listOfNotNull(handle, subscribers?.let { "${compact(it)} subscribers" }).joinToString(" · ")

/** Why it's flagged, in numbers. */
val Channel.lowEffortExplanation: String
    get() {
        val joined = joined
        val count = videoCount
        val numbers = if (joined != null && count != null) {
            val weeks = maxOf((System.currentTimeMillis() / 1000 - joined) / 604_800.0, 4.0)
            val perWeek = Math.round(count.toDouble() / weeks)
            ": it started ${relativeTime(joined)} and already has $count videos, about $perWeek a week"
        } else {
            ""
        }
        return "This channel looks mass-produced$numbers. yt-lite leaves channels like this out of " +
            "For you, Explore and Search (Settings)."
    }

private val joinedFormat: DateFormat = SimpleDateFormat("MMM yyyy", Locale.getDefault())

private fun compact(n: ULong): String =
    CompactDecimalFormat.getInstance(Locale.getDefault(), CompactDecimalFormat.CompactStyle.SHORT).format(n.toLong())
