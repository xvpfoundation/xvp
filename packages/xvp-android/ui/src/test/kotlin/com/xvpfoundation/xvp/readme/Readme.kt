@file:Suppress("unused", "UNUSED_VARIABLE")

package com.xvpfoundation.xvp.readme

import android.content.Context
import android.content.SharedPreferences
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.xvpfoundation.xvp.ByteSource
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.PlaybackPreferences
import com.xvpfoundation.xvp.PlayerEvent
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.ResumeStore
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.preparing
import com.xvpfoundation.xvp.ui.PlayerButton
import com.xvpfoundation.xvp.ui.PlayerColors
import com.xvpfoundation.xvp.ui.PlayerControls
import com.xvpfoundation.xvp.ui.PlayerSetting
import com.xvpfoundation.xvp.ui.PlayerTimeline
import com.xvpfoundation.xvp.ui.VideoPlayer
import com.xvpfoundation.xvp.ui.XvpPlayerView
import com.xvpfoundation.xvp.ui.pictureInPictureSource
import com.xvpfoundation.xvp.ui.rememberPictureInPictureState
import com.xvpfoundation.xvp.ui.rememberTimelineState
import com.xvpfoundation.xvp.ui.retainXvpPlayer
import com.xvpfoundation.xvp.withBytes
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant

// The README of the package shows this code, word for word. lab/shared/docs.test.mjs compares the two, so change both.
// Around the examples there is only what an app has anyway.

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            VideoPlayer(retainXvpPlayer(Media("https://example.com/film.m3u8"), playing = true))
        }
    }
}

class FilmModel(val player: XvpPlayer) : ViewModel(player) { // the view model closes the player
    init {
        player.play(Media("https://example.com/film.m3u8", title = "Night Signal"))
    }
}

class FilmActivity : ComponentActivity() {
    private val model: FilmModel by viewModels {
        viewModelFactory { initializer { FilmModel(XvpPlayer(applicationContext)) } }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.film)
        findViewById<XvpPlayerView>(R.id.video).player = model.player
    }
}

private fun open(player: XvpPlayer) {
    player.play(
        Media(
            "https://example.com/film.mpd",
            id = "film-42", // the same ID is the same film, whatever its address is
            title = "Night Signal",
            artwork = "https://example.com/film.jpg",
            start = 90.seconds,
            backups = listOf("https://other.example.com/film.mpd"),
        )
    )
}

private fun control(player: XvpPlayer) {
    player.togglePlay()
    player.seekTo(2.minutes) // exactly there
    player.seekBy(-10.seconds)
    player.stepForward()
    player.setSpeed(1.5f)
    player.setRepeatedRange(60.seconds..75.seconds)
}

private fun effects(player: XvpPlayer) {
    player.updateAudioEffects { it.copy(pitch = -2f) } // two semitones lower, at the same speed

    // In dB for each band, from 31 Hz to 16 kHz.
    player.updateAudioEffects { it.copy(equalizer = listOf(6f, 4f, 2f, 0f, 0f, 0f, 0f, 1f, 2f, 2f)) }
}

@Composable
private fun Title(player: XvpPlayer) {
    val state by player.state.collectAsStateWithLifecycle()
    BasicText(if (state.isWaiting) "One moment …" else state.metadata.title.orEmpty())
}

private fun queue(player: XvpPlayer, episodes: List<Media>) {
    player.play(episodes, index = 3)
    player.next()
    player.setRepeat(Repeat.All)
    player.updateQueue { queue -> queue.items.filterNot { it.id == "episode-7" } }
}

private fun markers() {
    val episode = Media(
        "https://example.com/episode-4.m3u8",
        title = "Episode 4",
        artist = "Night Signal",
        markers = listOf(Marker(MarkerKind.Intro, 40.seconds, 95.seconds), Marker(MarkerKind.Credits, 51.minutes)),
    )
}

private fun resume(context: Context) {
    val player = XvpPlayer(context, resumeStore = ResumeStore.onDisk(context))
}

class AccountPlaces(private val account: Account) : ResumeStore {
    override suspend fun load(mediaId: String): Duration? = account.place(mediaId)

    // Null says that the viewer has seen it to its end.
    override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) =
        account.setPlace(mediaId, position)
}

private fun tracks(player: XvpPlayer) {
    val tracks = player.state.value.tracks

    tracks.audio.find { it.language == "fr" }?.let(player::selectAudio)
    player.selectSubtitles(null) // off
    player.selectVideo(null) // the player chooses the quality again
}

private fun subtitles(player: XvpPlayer, uri: Uri) {
    val film = Media(
        "https://example.com/film.mp4",
        subtitles = listOf(SubtitleFile("https://example.com/film.de.srt", language = "de")),
    )
    player.addSubtitles(SubtitleFile(uri.toString(), label = "My file")) // later, such as one that the viewer has picked
}

private fun preferences(context: Context, settings: SharedPreferences) {
    val saved = PlaybackPreferences.decode(settings.getString("playback", null))
    val player = XvpPlayer(context, saved ?: PlaybackPreferences(audioLanguages = listOf("ar", "en")))

    // When the viewer leaves. What they have chosen is in it.
    settings.edit().putString("playback", player.state.value.preferences.encode()).apply()
}

private fun live(player: XvpPlayer, goal: Instant) {
    player.seekBy(-30.seconds) // as far back as the server keeps the stream
    player.seekToLive()
    player.progress().positionAt(goal)?.let(player::seekTo) // the date of a goal, if the stream has dates
}

private fun breaks(context: Context, prepareBreak: (Duration, ByteArray?) -> Unit) {
    val player = XvpPlayer(
        context,
        onEvent = { event ->
            if (event is PlayerEvent.TimedMetadata && event.scheme.startsWith("urn:scte:scte35")) {
                prepareBreak(event.start, event.data)
            }
        },
    )
}

@Composable
fun FilmScreen(film: Media) {
    val player = retainXvpPlayer(film, playing = true)
    val pip = rememberPictureInPictureState(player)
    var isFullscreen by rememberSaveable { mutableStateOf(false) }
    val isAlone = isFullscreen || pip.isActive
    BackHandler(enabled = isFullscreen) { isFullscreen = false }

    Column {
        VideoPlayer(
            player,
            Modifier.then(if (isAlone) Modifier.fillMaxSize() else Modifier.fillMaxWidth()).pictureInPictureSource(pip),
            controls = { PlayerControls(player, it, onFullscreenClick = { isFullscreen = !isFullscreen }) },
        )
        if (!isAlone) FilmDetails(film)
    }
}

private fun problem(player: XvpPlayer, context: Context) {
    val error = player.state.value.error
    if (error is XvpException.Http && error.status == 403) {
        signIn()
    } else if (error != null) {
        show(error.userMessage(context)) // a sentence in the language of the viewer
    }
}

private fun events(context: Context) {
    val player = XvpPlayer(
        context,
        onEvent = { event ->
            if (event is PlayerEvent.Finished) {
                val seen = event.statistics
                analytics.send(event.media.id, seen.startDelay, seen.played, seen.stallCount, event.error?.code)
            }
        },
    )
}

@Composable
private fun MoreControls(player: XvpPlayer, onBack: () -> Unit, onReport: (String) -> Unit) {
    VideoPlayer(
        player,
        controls = { controls ->
            PlayerControls(
                player,
                controls,
                colors = PlayerColors(accent = Color(0xFFFF6B00)),
                navigation = { PlayerButton(R.drawable.back, "Back", onBack) },
                settings = listOf(PlayerSetting("Report a problem") { onReport(player.report()) }),
            )
        },
    )
}

@Composable
fun FilmPlayer(player: XvpPlayer) {
    VideoPlayer(
        player,
        controls = { controls -> if (controls.isVisible) FilmBar(player, Modifier.align(Alignment.BottomCenter)) },
    )
}

@Composable
fun FilmBar(player: XvpPlayer, modifier: Modifier = Modifier) {
    val state by player.state.collectAsStateWithLifecycle()
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        if (state.canPause) {
            PlayerButton(R.drawable.pause, "Pause", player::pause)
        } else {
            PlayerButton(R.drawable.play, "Play", player::play)
        }
        PlayerTimeline(rememberTimelineState(player), Modifier.weight(1f).height(48.dp))
    }
}

private fun loader(context: Context, tokens: Tokens, vault: Vault) {
    val loader = MediaLoader.System
        .preparing { request ->
            if (!request.uri.startsWith("https://media.example.com/")) return@preparing request
            if (request.wasRefused) tokens.refresh()
            request.copy(headers = request.headers + ("Authorization" to "Bearer ${tokens.current()}"))
        }
        .withBytes("vault") { uri -> vault.open(uri.removePrefix("vault:")) }

    val player = XvpPlayer(context, loader = loader)
}

@Composable private fun FilmDetails(film: Media) = BasicText(film.title.orEmpty())

private fun signIn() = Unit

private fun show(text: String) = println(text)

private object analytics {
    fun send(vararg values: Any?) = println(values.contentToString())
}

interface Account {
    suspend fun place(id: String): Duration?

    suspend fun setPlace(id: String, position: Duration?)
}

private interface Tokens {
    suspend fun current(): String

    suspend fun refresh()
}

private interface Vault {
    suspend fun open(name: String): ByteSource
}

/** In an app, the build makes it. */
private object R {
    object layout {
        const val film = 1
    }

    object id {
        const val video = 2
    }

    object drawable {
        const val back = 3
        const val pause = 4
        const val play = 5
    }
}
