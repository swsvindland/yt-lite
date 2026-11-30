package local.ytlite.ui

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Headphones
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import java.util.Locale
import kotlin.coroutines.cancellation.CancellationException
import local.ytlite.core.AppModel
import local.ytlite.core.ageText
import local.ytlite.core.clock
import local.ytlite.core.compact
import local.ytlite.core.watchUrl
import uniffi.yt_lite_ffi.DescriptionLink
import uniffi.yt_lite_ffi.DescriptionPart
import uniffi.yt_lite_ffi.Video
import uniffi.yt_lite_ffi.VideoInfo

private const val DISLIKE_NOTE = "Estimated by Return YouTube Dislike"

private sealed interface InfoState {
    data object Loading : InfoState
    data class Loaded(val info: VideoInfo) : InfoState
    data object Failed : InfoState
    data object Offline : InfoState
}

/**
 * A video's details: the long-press menu's main actions, views, likes,
 * estimated dislikes, the date and the description. From the long-press menu
 * (closes when something plays) or the player's ⓘ (stays over the player; a
 * timestamp seeks it).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DetailsSheet(model: AppModel, video: Video, onDismiss: () -> Unit) {
    val sheetState = rememberModalBottomSheetState()
    // Its own actions (Mark as watched) change the video: show them.
    val library by model.libraryVersion.collectAsStateWithLifecycle()
    LaunchedEffect(library) { model.refreshDetails() }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .navigationBarsPadding()
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Header(model, video, onDismiss)
            Info(model, video, onDismiss)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Header(model: AppModel, video: Video, onDismiss: () -> Unit) {
    val context = LocalContext.current
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(video.title, style = MaterialTheme.typography.titleLarge)
        Text(
            listOfNotNull(video.channel, video.ageText, if (video.watched) "Watched" else null).joinToString(" · "),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
    val resumeAt = video.progress?.takeIf { !video.watched && !video.live }
        ?.let { p -> video.durationSecs?.let { (p * it.toDouble()).toLong() } }
    Button(
        onClick = { onDismiss(); model.play(video) },
        modifier = Modifier.fillMaxWidth(),
    ) {
        Icon(Icons.Rounded.PlayArrow, null)
        Spacer(Modifier.size(8.dp))
        Text(resumeAt?.let { "Resume at ${clock(it)}" } ?: if (video.live) "Watch live" else "Play")
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Action("Listen", Icons.Outlined.Headphones) { onDismiss(); model.play(video, audioOnly = true) }
        if (video.watched) {
            Action("Mark as unwatched", Icons.Outlined.VisibilityOff) { model.setWatched(video, false) }
        } else {
            Action("Mark as watched", Icons.Outlined.Visibility) { model.setWatched(video, true) }
        }
        Action("Share", Icons.Outlined.Share) {
            val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, video.watchUrl)
            context.startActivity(Intent.createChooser(send, null))
        }
    }
}

@Composable
private fun Action(label: String, icon: ImageVector, onClick: () -> Unit) {
    FilledTonalButton(onClick = onClick) {
        Icon(icon, null, Modifier.size(18.dp))
        Spacer(Modifier.size(8.dp))
        Text(label)
    }
}

@Composable
private fun Info(model: AppModel, video: Video, onDismiss: () -> Unit) {
    var state by remember(video.id) { mutableStateOf<InfoState>(InfoState.Loading) }
    var attempt by remember(video.id) { mutableIntStateOf(0) }
    // Keyed by the video: a sheet reopened on another video cancels this load,
    // so its result never lands on the wrong video.
    LaunchedEffect(video.id, attempt) {
        state = InfoState.Loading
        state = try {
            InfoState.Loaded(model.videoInfo(video.id))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (model.isOnline()) InfoState.Failed else InfoState.Offline
        }
    }
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    when (val s = state) {
        InfoState.Loading -> CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 3.dp)
        InfoState.Offline -> Text("Details need a connection", color = muted)
        InfoState.Failed -> Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Couldn't load details", color = muted)
            TextButton(onClick = { attempt++ }) { Text("Retry") }
        }
        is InfoState.Loaded -> {
            Stats(s.info, live = video.live)
            s.info.dateText?.let { Text(it, color = muted, style = MaterialTheme.typography.bodyMedium) }
            Description(s.info.description) { secs ->
                // Over the player (this video playing): seek it and stay. From a list: play from there.
                if (model.player.nowPlaying.value?.videoId != video.id) onDismiss()
                model.seek(video, secs.toDouble())
            }
        }
    }
}

@Composable
private fun Stats(info: VideoInfo, live: Boolean) {
    val items = listOfNotNull(
        // A live stream's count is the people watching it now.
        info.views?.let { "${compact(it)} ${if (live) "watching" else "views"}" },
        info.likes?.let { "${compact(it)} likes" },
        info.dislikes?.let { "~${compact(it)} dislikes" },
    )
    if (items.isEmpty()) return
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            items.joinToString(" · "),
            style = MaterialTheme.typography.bodyLarge,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        val likes = info.likes
        val dislikes = info.dislikes
        if (likes != null && dislikes != null && likes + dislikes > 0uL) {
            val share = likes.toDouble() / (likes + dislikes).toDouble()
            RatioBar(share)
            Row(Modifier.fillMaxWidth()) {
                Text(
                    String.format(Locale.getDefault(), "%.1f%% liked", share * 100),
                    style = MaterialTheme.typography.labelMedium,
                    color = muted,
                    modifier = Modifier.weight(1f),
                )
                Text(DISLIKE_NOTE, style = MaterialTheme.typography.labelMedium, color = muted)
            }
        } else if (dislikes != null) {
            Text(DISLIKE_NOTE, style = MaterialTheme.typography.labelMedium, color = muted)
        }
    }
}

/** The share of ratings that are likes; the dislike end never vanishes. */
@Composable
private fun RatioBar(share: Double) {
    val liked = share.coerceIn(0.01, 0.99).toFloat()
    Row(
        Modifier
            .fillMaxWidth()
            .height(4.dp)
            .semantics { contentDescription = "${(share * 100).toInt()} percent liked" },
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Box(
            Modifier
                .weight(liked)
                .height(4.dp)
                .background(MaterialTheme.colorScheme.onSurface, RoundedCornerShape(2.dp)),
        )
        Box(
            Modifier
                .weight(1f - liked)
                .height(4.dp)
                .background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(2.dp)),
        )
    }
}

/** Web links open in the browser; timestamps call [onSeek]. Starts at six lines. */
@Composable
private fun Description(parts: List<DescriptionPart>, onSeek: (UInt) -> Unit) {
    val plain = parts.joinToString("") { it.text }
    if (plain.isBlank()) return
    var expanded by remember(parts) { mutableStateOf(false) }
    // Show more only when six lines actually cut the text off.
    var cutOff by remember(parts) { mutableStateOf(false) }
    val linkStyle = TextLinkStyles(SpanStyle(color = MaterialTheme.colorScheme.primary))
    val text = buildAnnotatedString {
        for (part in parts) {
            when (val link = part.link) {
                is DescriptionLink.Url -> withLink(LinkAnnotation.Url(link.url, linkStyle)) { append(part.text) }
                is DescriptionLink.Seek ->
                    withLink(LinkAnnotation.Clickable("seek", linkStyle) { onSeek(link.secs) }) { append(part.text) }
                null -> append(part.text)
            }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        SelectionContainer {
            Text(
                text,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = if (expanded) Int.MAX_VALUE else 6,
                overflow = TextOverflow.Ellipsis,
                onTextLayout = { if (!expanded) cutOff = it.hasVisualOverflow },
            )
        }
        if (expanded || cutOff) {
            TextButton(onClick = { expanded = !expanded }) { Text(if (expanded) "Show less" else "Show more") }
        }
    }
}
