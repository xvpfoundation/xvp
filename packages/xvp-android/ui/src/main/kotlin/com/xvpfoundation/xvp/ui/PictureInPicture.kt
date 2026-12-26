@file:JvmName("PictureInPictureKt")

package com.xvpfoundation.xvp.ui

import android.app.AppOpsManager
import android.app.PictureInPictureParams
import android.content.pm.PackageManager
import android.graphics.Rect
import android.os.Build
import android.os.Process
import android.util.Log
import android.util.Rational
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onLayoutRectChanged
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.roundToIntRect
import androidx.compose.ui.unit.toOffset
import androidx.compose.ui.unit.toSize
import androidx.core.app.PictureInPictureModeChangedInfo
import androidx.core.util.Consumer
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpPlayer
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map

/**
 * The small window. On Android the whole activity goes into it, so show nothing but the video while [isActive].
 *
 * The activity needs `supportsPictureInPicture` in the manifest. Without it [isAvailable] is false, and the log says
 * why.
 */
@Stable
public class PictureInPictureState internal constructor(private val activity: ComponentActivity?) {

    private val isSupported = activity?.supportsSmallWindow() == true

    /** Whether the device, the viewer and the manifest allow it. */
    public var isAvailable: Boolean by mutableStateOf(false)
        private set

    /** Whether the activity is in the small window now. */
    public var isActive: Boolean by mutableStateOf(activity?.isInPictureInPictureMode == true)
        private set

    /** What Android has to know before it makes the window. */
    private data class Wishes(
        val video: VideoSize? = null,
        val place: IntRect? = null,
        val opensOnLeave: Boolean = false,
    )

    private var wishes = Wishes()

    init {
        renew()
    }

    /** Goes into the small window now, for a button of your own. Does nothing if it is not [isAvailable]. */
    public fun enter() {
        if (isAvailable) activity?.enterPictureInPictureMode(params())
    }

    /** Asks again, because the viewer can change it in the settings while the app is away. */
    internal fun renew() {
        isAvailable = isSupported && activity?.isSmallWindowAllowed() == true
    }

    /** Returns what ends it. */
    internal fun follow(): () -> Unit {
        if (activity == null) return {}
        val onMode = Consumer<PictureInPictureModeChangedInfo> { isActive = it.isInPictureInPictureMode }
        val onLeave = Runnable { if (wishes.opensOnLeave) enter() }
        activity.addOnPictureInPictureModeChangedListener(onMode)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) activity.addOnUserLeaveHintListener(onLeave)
        return {
            activity.removeOnPictureInPictureModeChangedListener(onMode)
            activity.removeOnUserLeaveHintListener(onLeave)
            wish(wishes.copy(opensOnLeave = false)) // the next screen may have no video
        }
    }

    internal fun wish(video: VideoSize?, opensOnLeave: Boolean) =
        wish(wishes.copy(video = video, opensOnLeave = opensOnLeave))

    internal fun wish(place: IntRect) = wish(wishes.copy(place = place))

    private fun wish(new: Wishes) {
        if (new == wishes) return
        wishes = new
        if (isSupported) activity?.setPictureInPictureParams(params())
    }

    private fun params(): PictureInPictureParams {
        val (video, place, opensOnLeave) = wishes
        val params = PictureInPictureParams.Builder().setAspectRatio(video?.toRational())
        if (place != null) {
            // Without the black bars, because the small window has none.
            val picture = pictureIn(place.size.toSize(), video, ContentScale.Fit).translate(place.topLeft.toOffset())
            params.setSourceRectHint(picture.roundToIntRect().run { Rect(left, top, right, bottom) })
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            params.setAutoEnterEnabled(opensOnLeave).setSeamlessResizeEnabled(true)
        }
        return params.build()
    }
}

/**
 * Follows [player] and the activity around this place.
 *
 * @param entersOnLeave goes into the small window when the viewer leaves the app while the video plays. Never on a TV,
 *   where the rules of Google forbid it
 */
@Composable
public fun rememberPictureInPictureState(player: XvpPlayer, entersOnLeave: Boolean = true): PictureInPictureState {
    val activity = LocalActivity.current as? ComponentActivity
    val state = remember(activity) { PictureInPictureState(activity) }
    val opensOnLeave = entersOnLeave && !isTv()
    DisposableEffect(state) {
        val end = state.follow()
        onDispose { end() }
    }
    // Not in the composition: that is a whole screen of the app, and each change of the player would compose it again.
    LaunchedEffect(state, player, opensOnLeave) {
        player.state
            .map { it.videoSize to it.isPlaying }
            .distinctUntilChanged()
            .collect { (video, isPlaying) -> state.wish(video, opensOnLeave && isPlaying && video != null) }
    }
    LifecycleResumeEffect(state) {
        state.renew()
        onPauseOrDispose {}
    }
    return state
}

/** Tells the small window where the video is, so that it grows out of it. */
public fun Modifier.pictureInPictureSource(state: PictureInPictureState): Modifier =
    onLayoutRectChanged(throttleMillis = 0, debounceMillis = 64) { if (!state.isActive) state.wish(it.boundsInWindow) }

/** Only this call says whether the manifest asks for the small window. */
private fun ComponentActivity.supportsSmallWindow(): Boolean {
    if (!packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return false
    return try {
        setPictureInPictureParams(PictureInPictureParams.Builder().build())
        true
    } catch (_: IllegalStateException) {
        Log.w("XVP", "No picture in picture: android:supportsPictureInPicture=\"true\" is missing in the manifest")
        false
    }
}

/** The viewer can forbid it to an app. */
private fun ComponentActivity.isSmallWindowAllowed(): Boolean =
    getSystemService(AppOpsManager::class.java)
        .checkOpNoThrow(AppOpsManager.OPSTR_PICTURE_IN_PICTURE, Process.myUid(), packageName) ==
        AppOpsManager.MODE_ALLOWED

/** Android throws if the shape is wider or higher than these. */
internal fun VideoSize.toRational(): Rational = Rational(width, height).coerceIn(Rational(100, 239), Rational(239, 100))
