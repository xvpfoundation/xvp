package com.xvpfoundation.xvp.android

import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.PlaybackStatistics
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.ui.R as XvpR
import com.xvpfoundation.xvp.ui.formatPlaybackTime
import com.xvpfoundation.xvp.ui.rememberTimelineState
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.DurationUnit

/**
 * Chapters, tracks and statistics: an example for UI of your own. All of it reads the state and calls the player, and
 * nothing here remembers what was chosen.
 *
 * @param edges what the end of the list keeps away from, such as the bar of the system
 */
@Composable
fun Details(player: XvpPlayer, modifier: Modifier, edges: WindowInsets, header: @Composable () -> Unit) {
    val context = LocalContext.current
    val state by player.state.collectAsStateWithLifecycle()
    val chapter = rememberTimelineState(player).chapter // changes with the chapter, not with the time
    val tracks = state.tracks
    val off = stringResource(XvpR.string.xvp_off)
    val now = tracks.currentVideo?.displayName(context)
    val automatic =
        if (now == null) stringResource(XvpR.string.xvp_automatic) else stringResource(XvpR.string.xvp_automatic_now, now)
    LazyColumn(
        Modifier.background(LocalPalette.current.canvas).then(modifier),
        contentPadding = edges.add(WindowInsets(12.dp, 16.dp, 12.dp, 16.dp)).asPaddingValues(),
    ) {
        item { Column(Modifier.padding(horizontal = 8.dp), Arrangement.spacedBy(16.dp)) { header() } }

        val items = state.queue.items
        if (items.size > 1) {
            choices(R.string.playlist, items.indices.toList(), state.queue.index, player::skipTo) { items[it].name }
        }
        choices(XvpR.string.xvp_chapters, state.chapters, chapter, { player.seekTo(it.start) }) {
            "${formatPlaybackTime(context, it.start)}   ${it.title}"
        }
        if (tracks.video.size > 1) {
            choices(XvpR.string.xvp_quality, listOf(null) + tracks.video, tracks.selectedVideo, player::selectVideo) {
                it?.displayName(context) ?: automatic
            }
        }
        if (tracks.audio.size > 1) {
            choices(XvpR.string.xvp_audio, tracks.audio, tracks.currentAudio, player::selectAudio) {
                it.displayName(context)
            }
        }
        // Forced ones are for everybody, so nobody chooses them.
        val subtitles = tracks.subtitles.filterNot { it.isForced }
        if (subtitles.isNotEmpty()) {
            val current = tracks.currentSubtitles.takeIf { it in subtitles }
            choices(XvpR.string.xvp_subtitles, listOf(null) + subtitles, current, player::selectSubtitles) {
                it?.displayName(context) ?: off
            }
            val second = player.availableSecondSubtitles()
            if (current != null && second.isNotEmpty()) {
                choices(XvpR.string.xvp_second_language, listOf(null) + second, tracks.secondSubtitles, player::selectSecondSubtitles) {
                    it?.displayName(context) ?: off
                }
            }
        }
        item { Statistics(player) }
    }
}

/** @param onClose null if the details are always there */
@Composable
fun Title(player: XvpPlayer, onClose: (() -> Unit)?) {
    val state by player.state.collectAsStateWithLifecycle()
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(state.title, style = Type.Title, maxLines = 2)
            state.metadata.artist?.let { Text(it, color = LocalPalette.current.quiet) }
        }
        if (onClose != null) IconButton(R.drawable.close, stringResource(R.string.close), onClose)
    }
}

/** What the viewer can do with any film. On a TV the focus starts here. */
@Composable
fun Choices(
    playsOn: Boolean,
    onPlaysOn: (Boolean) -> Unit,
    onAddSubtitles: () -> Unit,
    download: @Composable () -> Unit,
) {
    FlowRow(
        Modifier.takesFocusOnTv(),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Button(stringResource(R.string.add_subtitles), onAddSubtitles, XvpR.drawable.xvp_subtitles)
        // On a TV a film stops when the viewer leaves. Google asks for that.
        if (!isTv())
            Button(stringResource(R.string.play_on), { onPlaysOn(!playsOn) }, R.drawable.headphones, isOn = playsOn)
        download()
    }
}

/** A heading, and a line for each of the [options] with a mark at the [current] one. */
private fun <T> LazyListScope.choices(
    @StringRes title: Int,
    options: List<T>,
    current: T?,
    onChoose: (T) -> Unit,
    name: (T) -> String,
) {
    if (options.isEmpty()) return
    item { Headline(stringResource(title)) }
    items(options) { option ->
        val isCurrent = option == current
        Row(
            Modifier.fillMaxWidth()
                .clip(Rounded)
                .selectable(isCurrent, role = Role.RadioButton) { onChoose(option) }
                .heightIn(min = 48.dp)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val color = if (isCurrent) LocalPalette.current.accent else LocalPalette.current.body
            Text(name(option), Modifier.weight(1f), color = color)
            if (isCurrent) Icon(XvpR.drawable.xvp_selected, label = null, color = color)
        }
    }
}

@Composable
private fun Headline(text: String) =
    Text(text, Modifier.padding(start = 8.dp, top = 20.dp, bottom = 4.dp).semantics { heading() }, Type.Label)

/** These numbers change all the time, so they are not in the state. */
@Composable
private fun Statistics(player: XvpPlayer) {
    val context = LocalContext.current
    val numbers = remember(player) { player.statistics(every = 1.seconds) }
    val now by numbers.collectAsStateWithLifecycle(PlaybackStatistics())
    Column(Modifier.fillMaxWidth()) {
        Headline(stringResource(R.string.statistics))
        Fact(R.string.video_decoder, now.videoDecoder)
        Fact(R.string.audio_decoder, now.audioDecoder)
        Fact(R.string.pictures, stringResource(R.string.pictures_value, now.shownPictures, now.droppedPictures))
        Fact(R.string.start_delay, now.startDelay?.inSeconds())
        Fact(R.string.stalls, stringResource(R.string.stalls_value, now.stallCount, now.stallTime.inSeconds()))
        Fact(R.string.buffered, now.bufferedAhead.inSeconds())
        Fact(R.string.memory, Formatter.formatShortFileSize(context, now.memoryBytes))
        now.bandwidth?.let { bandwidth ->
            val received = Formatter.formatShortFileSize(context, now.receivedBytes)
            Fact(R.string.network, stringResource(R.string.network_value, bandwidth / 1e6, received))
        }
    }
}

@Composable
private fun Fact(@StringRes name: Int, value: String?) {
    Row(Modifier.padding(horizontal = 8.dp, vertical = 5.dp), Arrangement.spacedBy(12.dp)) {
        Text(stringResource(name), Modifier.weight(2f), Type.Small, LocalPalette.current.quiet)
        Text(value ?: stringResource(R.string.none), Modifier.weight(3f), Type.Small, maxLines = 2)
    }
}

private fun Duration.inSeconds(): String = toString(DurationUnit.SECONDS, decimals = 1)
