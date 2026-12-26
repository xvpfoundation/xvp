package com.xvpfoundation.xvp.ui

import android.content.Context
import android.content.res.Configuration
import android.content.res.Configuration.UI_MODE_TYPE_NORMAL
import android.content.res.Configuration.UI_MODE_TYPE_TELEVISION
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.SurfaceTexture
import android.graphics.drawable.GradientDrawable
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.WindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.FontScale
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.LayoutDirection
import androidx.compose.ui.test.Locales
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.UiMode
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.then
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import java.io.File
import java.lang.reflect.Proxy
import java.util.Locale
import kotlin.math.roundToInt
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.DurationUnit
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.TestScope
import org.junit.rules.TestRule
import org.junit.runner.Description
import org.junit.runners.model.Statement
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.InputDeviceBuilder

/** Where a test shows a player, on a screen of any size. Players have the clock of the test. */
internal class Stage : TestRule {
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val scope by lazy { TestScope(rule.mainClock.scheduler) }
    private var language = "en"

    /** What the device has let the hand feel. */
    val felt = mutableListOf<HapticFeedbackType>()
    private val haptics =
        object : HapticFeedback {
            override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
                felt += hapticFeedbackType
            }
        }

    /** Those of the player that [play] shows. */
    lateinit var controls: ControlsState
        private set

    override fun apply(base: Statement, description: Description): Statement {
        val test =
            object : Statement() {
                override fun evaluate() {
                    try {
                        base.evaluate()
                    } finally {
                        // The test ends when nobody has anything to do any more, and a live stream always has.
                        scope.backgroundScope.cancel()
                    }
                }
            }
        return rule.apply(test, description)
    }

    /** What has keys, and which ones. */
    enum class Keys(val type: Int) {
        Keyboard(InputDevice.KEYBOARD_TYPE_ALPHABETIC),
        Remote(InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC),
    }

    enum class Device(val size: DpSize) {
        Phone(DpSize(360.dp, 780.dp)),
        PhoneOnItsSide(DpSize(800.dp, 360.dp)),
        Tablet(DpSize(1280.dp, 800.dp)),
        Tv(DpSize(960.dp, 540.dp)),

        /** One of many players in a list or a grid. */
        Tile(DpSize(200.dp, 112.dp)),
    }

    fun simulation(catalog: (Media) -> SimulatedMedia = { Films.film }): PlayerSimulation =
        PlayerSimulation(scope, catalog = catalog)

    /** @param isWindow whether the window ends where the screen of this device does */
    fun show(
        device: Device = Device.Phone,
        language: String = "en",
        fontScale: Float = 1f,
        hasKeys: Boolean = device == Device.Tv,
        isWindow: Boolean = false,
        content: @Composable () -> Unit,
    ) {
        this.language = language
        val direction = if (language == "ar") LayoutDirection.Rtl else LayoutDirection.Ltr
        val isTv = device == Device.Tv
        rule.setContent {
            DeviceConfigurationOverride(
                DeviceConfigurationOverride.ForcedSize(device.size) then
                    DeviceConfigurationOverride.FontScale(fontScale) then
                    DeviceConfigurationOverride.Locales(LocaleList(language)) then
                    DeviceConfigurationOverride.LayoutDirection(direction) then
                    DeviceConfigurationOverride.UiMode(if (isTv) UI_MODE_TYPE_TELEVISION else UI_MODE_TYPE_NORMAL)
            ) {
                val inputMode = LocalInputModeManager.current
                LaunchedEffect(inputMode) {
                    val _ = inputMode.requestInputMode(if (hasKeys) InputMode.Keyboard else InputMode.Touch)
                }
                BoxWithConstraints(Modifier.fillMaxSize().background(Color.White).testTag(TAG)) {
                    val real = LocalWindowInfo.current
                    val size = IntSize(constraints.maxWidth, constraints.maxHeight)
                    val window = remember(real, size) { if (isWindow) Window(real, size) else real }
                    CompositionLocalProvider(
                        LocalHapticFeedback provides haptics,
                        LocalWindowInfo provides window,
                        content = content,
                    )
                }
            }
        }
    }

    /** A film that plays, with everything on top of it. */
    @IgnorableReturnValue
    fun play(
        items: List<Media> = listOf(Films.house),
        item: SimulatedMedia = Films.film,
        device: Device = Device.Phone,
        language: String = "en",
        fontScale: Float = 1f,
        hasKeys: Boolean = device == Device.Tv,
        isWindow: Boolean = false,
        input: PlayerInput = PlayerInput(),
        settings: List<PlayerSetting> = emptyList(),
        onFullscreenClick: (() -> Unit)? = {},
    ): PlayerSimulation {
        val simulation = simulation { item }
        val player = simulation.player
        player.play(items)
        show(device, language, fontScale, hasKeys, isWindow) {
            VideoPlayer(
                player = player,
                modifier = if (device == Device.Phone) Modifier.fillMaxWidth() else Modifier.fillMaxSize(),
                controls = {
                    controls = it
                    PlayerControls(
                        player = player,
                        state = it,
                        modifier = Modifier.matchParentSize(),
                        input = input,
                        onFullscreenClick = onFullscreenClick,
                        settings = settings,
                    )
                },
            )
        }
        makeSurfaces()
        wait(150.milliseconds) // the film loads
        return simulation
    }

    /** A text in the language of the viewer. */
    fun text(@StringRes id: Int, vararg values: Any): String = context.getString(id, *values)

    /** The same for a number of something. */
    fun plural(@PluralsRes id: Int, count: Int): String = context.resources.getQuantityString(id, count, count)

    private val context: Context
        get() {
            val configuration = Configuration().apply { setLocale(Locale.forLanguageTag(language)) }
            return rule.activity.createConfigurationContext(configuration)
        }

    /** What a screen reader calls so. */
    fun button(@StringRes id: Int): SemanticsNodeInteraction = rule.onNodeWithContentDescription(text(id))

    fun button(label: String): SemanticsNodeInteraction = rule.onNodeWithContentDescription(label)

    /** What says so on the screen. */
    fun words(@StringRes id: Int, vararg values: Any): SemanticsNodeInteraction =
        rule.onNodeWithText(text(id, *values))

    /** Lets [time] pass, after what the test has changed can be seen. */
    fun wait(time: Duration) {
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(time.inWholeMilliseconds)
    }

    /**
     * Presses a key such as Android sends it, so that the focus moves, too.
     *
     * @param held how long. It repeats like a real one
     */
    fun press(key: Int, held: Duration = Duration.ZERO, from: Keys = Keys.Remote, meta: Int = 0) {
        val device = InputDeviceBuilder.newBuilder().setId(1).setName(from.name).setKeyboardType(from.type).build()
        val start = SystemClock.uptimeMillis()
        fun send(action: Int, after: Duration, repetition: Int = 0) {
            val time = start + after.inWholeMilliseconds
            val event = KeyEvent(start, time, action, key, repetition, meta, device.id, 0)
            shadowOf(event).setDevice(device)
            rule.runOnUiThread { rule.activity.window.decorView.dispatchKeyEvent(event) }
            rule.waitForIdle()
        }
        send(KeyEvent.ACTION_DOWN, Duration.ZERO)
        var time = 400.milliseconds
        var repetition = 0
        if (time <= held) wait(time)
        while (time <= held) {
            send(KeyEvent.ACTION_DOWN, time, ++repetition)
            wait(50.milliseconds)
            time += 50.milliseconds
        }
        send(KeyEvent.ACTION_UP, held)
        wait(32.milliseconds) // the focus follows what comes and goes in the next frame
    }

    /** What has the focus, as a screen reader says it. Null if nothing has it. */
    val focused: String?
        get() {
            val nodes = rule.onAllNodes(isFocused()).fetchSemanticsNodes()
            val config = nodes.singleOrNull()?.config ?: return null
            return config.getOrNull(SemanticsProperties.ContentDescription)?.first()
                ?: config.getOrNull(SemanticsProperties.Text)?.first()?.text
        }

    /** Without what a frame of the test more or less makes of it. */
    fun position(player: XvpPlayer): Duration =
        rule.runOnIdle { player.position() }.toDouble(DurationUnit.SECONDS).roundToInt().seconds

    /** All of the activity, from the top to the bottom. */
    val views: Sequence<View>
        get() = sequence {
            val rest = mutableListOf<View>(rule.activity.findViewById(android.R.id.content))
            while (rest.isNotEmpty()) {
                val view = rest.removeLast()
                yield(view)
                if (view is ViewGroup) for (at in 0..<view.childCount) rest += view.getChildAt(at)
            }
        }

    /** Robolectric makes no surfaces. This gives one to each video, so that it shows its pictures. */
    fun makeSurfaces() {
        rule.runOnIdle {
            for (view in views.filterIsInstance<SurfaceView>()) {
                val surface = Surface(SurfaceTexture(0))
                val holder =
                    Proxy.newProxyInstance(javaClass.classLoader, arrayOf(SurfaceHolder::class.java)) { _, method, _ ->
                        if (method.name == "getSurface") surface else error("nobody needs ${method.name}")
                    } as SurfaceHolder
                for (callback in shadowOf(view).fakeSurfaceHolder.callbacks) {
                    callback.surfaceCreated(holder)
                    callback.surfaceChanged(holder, 0, view.width, view.height)
                }
            }
        }
        rule.waitForIdle()
    }

    /** What one sees now. The pictures of a film are its colors at sunset. */
    fun picture(): Bitmap {
        rule.waitForIdle()
        val place = rule.onNodeWithTag(TAG).fetchSemanticsNode().boundsInRoot
        val picture = Bitmap.createBitmap(place.width.roundToInt(), place.height.roundToInt(), Bitmap.Config.ARGB_8888)
        rule.runOnUiThread {
            for (view in views.filterIsInstance<SurfaceView>()) {
                view.background = GradientDrawable(GradientDrawable.Orientation.TL_BR, sunset)
            }
            val view = rule.activity.findViewById<View>(android.R.id.content)
            view.draw(Canvas(picture).apply { translate(-place.left, -place.top) })
        }
        return picture
    }

    /** Keeps the picture for somebody who looks at it, in the folder that `XVP_SCREENSHOTS` names. */
    fun save(name: String) {
        val folder = System.getenv("XVP_SCREENSHOTS") ?: return
        val file = File(folder, "$name.png").apply { parentFile?.mkdirs() }
        file.outputStream().use { picture().compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private class Window(real: WindowInfo, override val containerSize: IntSize) : WindowInfo by real

    companion object {
        const val TAG = "stage"
        private val sunset = intArrayOf(0xFFFFE0B0.toInt(), 0xFFE08050.toInt(), 0xFF204060.toInt())
    }
}
