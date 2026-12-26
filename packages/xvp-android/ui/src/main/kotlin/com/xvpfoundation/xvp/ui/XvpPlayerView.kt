package com.xvpfoundation.xvp.ui

import android.content.Context
import android.util.AttributeSet
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.AbstractComposeView
import androidx.compose.ui.res.stringResource
import androidx.core.content.withStyledAttributes
import com.xvpfoundation.xvp.VideoFit
import com.xvpfoundation.xvp.XvpPlayer

/**
 * [VideoPlayer] with its controls for a layout of views. In XML: `app:xvp_fit`, `app:xvp_shows_title` and
 * `app:xvp_accent`. It needs a `ComponentActivity` or a fragment around it, as all of Compose does.
 *
 * The controls stay away from the bars of the system and from the camera by themselves, unless a view around it has
 * taken care of that. For buttons and controls of your own put a [VideoPlayer] into a `ComposeView`.
 */
public class XvpPlayerView
@JvmOverloads
constructor(context: Context, attrs: AttributeSet? = null, defStyleAttr: Int = 0) :
    AbstractComposeView(context, attrs, defStyleAttr) {

    /** The player to show. The view never closes it. */
    public var player: XvpPlayer? by mutableStateOf(null)

    /** How the video fills the view if that has another shape. */
    public var fit: VideoFit by mutableStateOf(VideoFit.Fit)

    /** Whether the controls say what is playing. Switch it off if your layout does. */
    public var showsTitle: Boolean by mutableStateOf(true)

    /** The colors of the controls. */
    public var colors: PlayerColors by mutableStateOf(PlayerColors())

    /** How the controls answer to fingers and keys. */
    public var input: PlayerInput by mutableStateOf(PlayerInput())

    /** Lines of the app at the end of the settings. */
    public var settings: List<PlayerSetting> by mutableStateOf(emptyList())

    /** What the button for the full screen does, on the main thread. Null shows no button. */
    public var onFullscreenClick: (() -> Unit)? by mutableStateOf(null)

    /**
     * What the button in front of the title does, on the main thread: it leads out of the player. Null shows no button.
     * A TV never shows it, because the remote control has a key for that.
     */
    public var onBackClick: (() -> Unit)? by mutableStateOf(null)

    init {
        context.withStyledAttributes(attrs, R.styleable.XvpPlayerView, defStyleAttr) {
            fit = VideoFit.entries[getInt(R.styleable.XvpPlayerView_xvp_fit, 0)]
            showsTitle = getBoolean(R.styleable.XvpPlayerView_xvp_shows_title, true)
            val accent = getColor(R.styleable.XvpPlayerView_xvp_accent, colors.accent.toArgb())
            colors = PlayerColors(accent = Color(accent))
        }
    }

    /** Shows the [player] with its controls, or black while there is none. */
    @Composable
    override fun Content() {
        val player = player
        if (player == null) {
            Box(Modifier.videoShape { null }.background(Color.Black))
            return
        }
        VideoPlayer(
            player = player,
            contentScale =
                when (fit) {
                    VideoFit.Fit -> ContentScale.Fit
                    VideoFit.Crop -> ContentScale.Crop
                    VideoFit.Stretch -> ContentScale.FillBounds
                },
            controls = { controls ->
                PlayerControls(
                    player = player,
                    state = controls,
                    modifier = Modifier.matchParentSize(),
                    input = input,
                    colors = colors,
                    onFullscreenClick = onFullscreenClick,
                    settings = settings,
                    navigation = { BackButton() },
                    title = { if (showsTitle) PlayerTitle(player) },
                )
            },
        )
    }

    @Composable
    private fun BackButton() {
        val onClick = onBackClick
        if (onClick == null || isTv()) return
        PlayerButton(R.drawable.xvp_back, stringResource(R.string.xvp_back), onClick)
    }
}
