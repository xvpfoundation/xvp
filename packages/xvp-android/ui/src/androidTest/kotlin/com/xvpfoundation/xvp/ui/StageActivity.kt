package com.xvpfoundation.xvp.ui

import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.DarkMode
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.FontScale
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.LayoutDirection
import androidx.compose.ui.test.Locales
import androidx.compose.ui.test.UiMode
import androidx.compose.ui.test.then
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Repeat
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

/**
 * A screen such as an app has it: a player with some words under it, a full screen and the small window. A person can
 * look at it, too, after the APK of the tests is installed:
 *
 *     adb shell am start -S -n com.xvpfoundation.xvp.ui.test/com.xvpfoundation.xvp.ui.StageActivity --es film live
 */
class StageActivity : ComponentActivity() {

    /** Null until the first frame. */
    var player: XvpPlayer? = null
        private set

    /** Null until the first frame, and with a view. */
    var controls: ControlsState? = null
        private set

    var isFullscreen: Boolean by mutableStateOf(false)
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Android allows no server on the main thread.
        val films = runBlocking(Dispatchers.IO) { FilmServer.of(applicationContext) }
        val scene = Scene(intent, films.address)
        isFullscreen = savedInstanceState?.getBoolean(FULLSCREEN) ?: scene.isFullscreen
        if (scene.isSideways) requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
        if (scene.isView) showView(scene) else setContent { scene.On { Screen(scene) } }
    }

    /** As an app without Compose has it. The view is all of its window. */
    private fun showView(scene: Scene) {
        val player = XvpPlayer(this)
        if (scene.plays) player.play(scene.items) else player.open(scene.items)
        lifecycle.addObserver(
            LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_DESTROY) player.close() }
        )
        val view = XvpPlayerView(this)
        view.player = player
        view.onBackClick = ::finish
        setContentView(view)
        this.player = player
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(FULLSCREEN, isFullscreen)
    }

    @Composable
    private fun Screen(scene: Scene) {
        val player = retainXvpPlayer(scene.items, playing = scene.plays)
        SideEffect { this.player = player }
        LaunchedEffect(player) { if (scene.repeats) player.setRepeat(Repeat.One) }
        val small = rememberPictureInPictureState(player)
        val isAlone = isFullscreen || small.isActive
        val isTv = intent.getStringExtra("device") == "tv"
        BackHandler(isFullscreen) { isFullscreen = false }
        // A TV has none. To hide them would bring a notice of Android that takes the keys.
        SystemBars(isVisible = !isFullscreen || isTv)
        val isDark = isSystemInDarkTheme()
        Column(Modifier.fillMaxSize().background(if (isDark) Color(0xFF101010) else Color.White)) {
            VideoPlayer(
                player = player,
                modifier =
                    if (isAlone) Modifier.fillMaxSize().pictureInPictureSource(small)
                    else Modifier.statusBarsPadding().width(scene.width).pictureInPictureSource(small),
                controls = {
                    SideEffect { controls = it }
                    PlayerControls(
                        player = player,
                        state = it,
                        input = PlayerInput(swipes = scene.hasSwipes),
                        onFullscreenClick = { isFullscreen = !isFullscreen },
                        navigation = {
                            if (isFullscreen && !isTv)
                                PlayerButton(R.drawable.xvp_back, "Leave", { isFullscreen = false })
                        },
                    )
                },
            )
            if (!isAlone) {
                val style = TextStyle(if (isDark) Color.White else Color.Black, 16.sp)
                BasicText("What the app says about it", Modifier.padding(16.dp), style)
            }
        }
    }

    private companion object {
        const val FULLSCREEN = "fullscreen"
    }
}

@Composable
private fun SystemBars(isVisible: Boolean) {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window, isVisible) {
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (!isVisible) bars.hide(WindowInsetsCompat.Type.systemBars())
        onDispose { bars.show(WindowInsetsCompat.Type.systemBars()) }
    }
}

/** What the intent asks for. */
private class Scene(intent: Intent, private val address: String) {
    private val film = intent.getStringExtra("film") ?: "stream"
    private val device = intent.getStringExtra("device")
    private val language = intent.getStringExtra("language")
    private val fontScale = intent.getFloatExtra("font", 1f)
    private val isDark = intent.getBooleanExtra("dark", false)
    val isFullscreen = intent.getBooleanExtra("fullscreen", false)
    val hasSwipes = intent.getBooleanExtra("swipes", false)
    val plays = intent.getBooleanExtra("plays", true)
    val repeats = intent.getBooleanExtra("repeats", false)
    val isView = intent.getBooleanExtra("view", false)
    val isSideways = intent.getBooleanExtra("sideways", false)

    /** That of the player in the page. */
    val width: Dp = intent.getIntExtra("width", 10_000).dp // no window is so wide, so it is as wide as the window

    val items: List<Media> = film.split(',').map(::media)

    private fun media(name: String): Media =
        when (name) {
            "stream" ->
                Media(
                    uri = "${address}stream/master.m3u8",
                    title = "Two birds at sea",
                    artist = "Season 1, episode 3",
                    chapters =
                        listOf(
                            Chapter("Morning", Duration.ZERO),
                            Chapter("The long way home", 5.seconds),
                            Chapter("Evening", 9.seconds),
                        ),
                    markers = listOf(Marker(MarkerKind.Intro, 1.seconds, 5.seconds)),
                )
            "live" -> Media("${address}stream/live.m3u8", title = "The harbour", artist = "Live from the bridge")
            "song" -> Media("${address}stream/english.m3u8", title = "A voice", artist = "Nobody")
            "missing" -> Media("${address}nothing.mp4", title = "Nothing at all")
            else -> Media("$address$name", title = name) // a file of the tests
        }

    /** As on another device, or for somebody with other settings. */
    @Composable
    fun On(content: @Composable () -> Unit) {
        val overrides = buildList {
            when (device) {
                "tablet" -> add(DeviceConfigurationOverride.ForcedSize(DpSize(1280.dp, 800.dp)))
                "tv" -> {
                    add(DeviceConfigurationOverride.ForcedSize(DpSize(960.dp, 540.dp)))
                    add(DeviceConfigurationOverride.UiMode(Configuration.UI_MODE_TYPE_TELEVISION))
                }
            }
            if (fontScale != 1f) add(DeviceConfigurationOverride.FontScale(fontScale))
            if (isDark) add(DeviceConfigurationOverride.DarkMode(true))
            if (language != null) {
                add(DeviceConfigurationOverride.Locales(LocaleList(language)))
                if (language == "ar") add(DeviceConfigurationOverride.LayoutDirection(LayoutDirection.Rtl))
            }
        }
        val all = overrides.reduceOrNull { all, next -> all then next }
        if (all == null) content() else DeviceConfigurationOverride(all, content)
    }
}
