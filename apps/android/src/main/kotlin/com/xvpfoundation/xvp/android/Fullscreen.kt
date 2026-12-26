package com.xvpfoundation.xvp.android

import android.annotation.SuppressLint
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.FocusRequesterModifierNode
import androidx.compose.ui.focus.requestFocus
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.XvpPlayer
import kotlinx.coroutines.launch

@Composable
fun isTv(): Boolean =
    LocalConfiguration.current.uiMode and Configuration.UI_MODE_TYPE_MASK == Configuration.UI_MODE_TYPE_TELEVISION

/**
 * Whether there is only the video, and whether its details lie over it. The rest of the screen asks this, so that it is
 * decided in one place.
 *
 * @param wanted the viewer has tapped the button
 * @param given the device has no room for more, or it is a TV
 * @param details the viewer wants them over the video
 */
@Stable
class FullscreenState(wanted: MutableState<Boolean>, given: State<Boolean>, details: MutableState<Boolean>) {
    var isWanted: Boolean by wanted
        private set

    private val isGiven: Boolean by given
    private var wantsDetails: Boolean by details

    /** Takes the focus of a remote control. */
    val video = FocusRequester()

    val isOn: Boolean
        get() = isWanted || isGiven

    /** They are always there if there is room for them. */
    val showsDetails: Boolean
        get() = wantsDetails || !isOn

    /** For the button. Null if there is nothing to choose: who has turned a phone turns it back. */
    val onClick: (() -> Unit)?
        get() = if (isGiven && !isWanted) null else ({ isWanted = !isWanted })

    /** Returns false if the viewer has not asked for the full screen. */
    fun leave(): Boolean = isWanted.also { isWanted = false }

    fun toggleDetails() = if (wantsDetails) closeDetails() else wantsDetails = true

    fun closeDetails() {
        video.requestFocus() // before the button that has the focus is gone
        wantsDetails = false
    }
}

/**
 * Remembers it, and lets the window and the back button follow.
 *
 * @param isSmall the whole app is in the small window
 */
@SuppressLint("ConfigurationScreenWidthHeight") // LocalWindowInfo has the old size on Android 8 when a device turns
@Composable
fun rememberFullscreenState(player: XvpPlayer, isSmall: Boolean): FullscreenState {
    val window = LocalConfiguration.current
    val isPhoneOnItsSide = window.screenHeightDp < 480 && window.screenWidthDp > window.screenHeightDp
    val isGiven = rememberUpdatedState(isPhoneOnItsSide || isTv() || isSmall)
    val isWanted = rememberSaveable { mutableStateOf(false) }
    val wantsDetails = rememberSaveable { mutableStateOf(false) }
    val fullscreen = remember { FullscreenState(isWanted, isGiven, wantsDetails) }

    val state by player.state.collectAsStateWithLifecycle()
    val isWide = (state.videoSize?.aspectRatio ?: 0f) > 1f
    FullscreenWindow(fullscreen.isOn, turns = fullscreen.isWanted && isWide)
    BackHandler(enabled = fullscreen.isWanted) { fullscreen.leave() }
    // The last one is asked first.
    BackHandler(enabled = fullscreen.isOn && fullscreen.showsDetails) { fullscreen.closeDetails() }
    return fullscreen
}

/** The bars of the system next to the dark player. */
@Composable
fun DarkSystemBars() {
    val activity = LocalActivity.current as? ComponentActivity ?: return
    DisposableEffect(activity) {
        // The list of details goes under the buttons of the system, so these get a shade. For gestures there is none.
        val shade = Color.argb(0x80, 0x1b, 0x1b, 0x1b)
        activity.enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.auto(shade, shade) { true })
        onDispose { activity.enableEdgeToEdge() }
    }
}

/**
 * The window belongs to the app and not to the SDK, so this is up to the app: the full screen has no bars.
 *
 * @param turns turns a phone on its side. Android does not turn larger screens for an app
 */
@Composable
private fun FullscreenWindow(isFullscreen: Boolean, turns: Boolean) {
    val activity = LocalActivity.current as? ComponentActivity ?: return
    if (isFullscreen) {
        DisposableEffect(activity) {
            val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
            bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars.hide(WindowInsetsCompat.Type.systemBars())
            onDispose { bars.show(WindowInsetsCompat.Type.systemBars()) }
        }
    }
    val isPhone = LocalConfiguration.current.smallestScreenWidthDp < 600
    if (turns && isPhone) {
        DisposableEffect(activity) {
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            onDispose { activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
        }
    }
}

/** On a TV something has to have the focus from the start, because a remote control has nothing else. */
@Composable
fun Modifier.takesFocusOnTv(): Modifier = if (isTv()) this then TakesFocus else this

private data object TakesFocus : ModifierNodeElement<TakesFocus.Node>() {
    override fun create() = Node()

    override fun update(node: Node) = Unit

    override fun InspectorInfo.inspectableProperties() = Unit

    class Node : Modifier.Node(), FocusRequesterModifierNode {
        override fun onAttach() {
            coroutineScope.launch { requestFocus() } // once what is in it is there as well
        }
    }
}

/**
 * Puts the details below the video, or beside it if the window is wide. In the full screen they lie over it.
 *
 * It calls [video] once for all of these. So the surface of the video stays the same, and the picture never goes away.
 */
@Composable
fun VideoAndDetails(
    isFullscreen: Boolean,
    modifier: Modifier = Modifier,
    video: @Composable () -> Unit,
    details: @Composable () -> Unit,
) {
    Layout(listOf(video, details), modifier) { (videos, panes), window ->
        val width = window.maxWidth
        val height = window.maxHeight
        val isBeside = width > height
        val paneWidth = if (isBeside) 380.dp.roundToPx().coerceAtMost(width / 2) else width
        val room =
            when {
                isFullscreen -> Constraints.fixed(width, height)
                // The video finds its height by itself, from its shape.
                isBeside -> Constraints(minWidth = width - paneWidth, maxWidth = width - paneWidth, maxHeight = height)
                else -> Constraints(minWidth = width, maxWidth = width, maxHeight = height * 3 / 5)
            }
        val picture = videos.single().measure(room)
        val top = if (isBeside) 0 else if (isFullscreen) height / 3 else picture.height
        val pane = panes.singleOrNull()?.measure(Constraints.fixed(paneWidth, height - top))
        layout(window.constrainWidth(width), window.constrainHeight(height)) {
            picture.placeRelative(0, if (isBeside) (height - picture.height) / 2 else 0)
            pane?.placeRelative(width - paneWidth, top)
        }
    }
}
