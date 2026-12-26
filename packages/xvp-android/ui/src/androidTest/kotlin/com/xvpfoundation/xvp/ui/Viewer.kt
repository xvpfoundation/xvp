package com.xvpfoundation.xvp.ui

import android.app.Instrumentation
import android.content.Intent
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsOwner
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getAllSemanticsNodes
import androidx.compose.ui.semantics.getOrNull
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpPlayer
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import org.junit.rules.ExternalResource

/**
 * Somebody who looks at a [StageActivity]. Finds things and clicks on them as TalkBack does, by what they are called.
 * Fingers and keys are for what has no name.
 */
internal class Viewer : ExternalResource() {
    private val instrumentation: Instrumentation = InstrumentationRegistry.getInstrumentation()
    private val automation = instrumentation.uiAutomation

    lateinit var activity: StageActivity
        private set

    val films: FilmServer by lazy { FilmServer.of(instrumentation.targetContext) }

    val player: XvpPlayer
        get() = checkNotNull(activity.player)

    val state: PlayerState
        get() = player.state.value

    /** @param change what the intent asks for, see [StageActivity] */
    fun open(film: String, change: Intent.() -> Unit = {}) {
        val intent =
            Intent(instrumentation.targetContext, StageActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
                .putExtra("film", film)
                .apply(change)
        // Nobody touches a TV, and as long as somebody does nothing keeps the focus.
        instrumentation.setInTouchMode(intent.getStringExtra("device") != "tv")
        activity = instrumentation.startActivitySync(intent) as StageActivity
        awaitPlayer()
        if (activity.isFullscreen) agree()
    }

    private fun awaitPlayer() {
        val start = TimeSource.Monotonic.markNow()
        while (activity.player == null && start.elapsedNow() < 20.seconds) SystemClock.sleep(20)
    }

    /** Android explains the full screen once on each device. */
    private fun agree() {
        SystemClock.sleep(1000)
        // Android 8 writes it in capitals.
        listOf("Got it", "GOT IT").firstOrNull { find(it) != null }?.let(::click)
    }

    /** Since when a finger is on the screen. Null if there is none. */
    private var touchedSince: Long? = null

    /** A test that failed may have left a finger there. Then Android takes no other, and every later test fails, too. */
    private fun letGo() {
        val since = touchedSince ?: return
        send(MotionEvent.ACTION_CANCEL, 0f, 0f, since, SystemClock.uptimeMillis())
    }

    override fun after() {
        letGo()
        films.mood = FilmServer.Mood.Fine
        if (::activity.isInitialized) instrumentation.runOnMainSync { activity.finish() }
        instrumentation.waitForIdleSync()
    }

    /** Waits until it is so. Nobody tells when, so this looks again and again. */
    fun await(what: String, patience: Duration = 10.seconds, isSo: () -> Boolean) {
        val start = TimeSource.Monotonic.markNow()
        while (!isSo()) {
            if (start.elapsedNow() > patience) {
                throw AssertionError("Not $what within $patience: $names, $mode on $focused, $state")
            }
            SystemClock.sleep(20)
        }
    }

    /** Where something with this name is. Null if it is not on the screen. */
    fun find(name: String): Rect? = search(name)?.run { Rect().also(::getBoundsInScreen) }

    /** What is on the screen. Android keeps an older one, and forgets it with a new service info. */
    private val root: AccessibilityNodeInfo?
        get() {
            automation.serviceInfo = automation.serviceInfo
            return automation.rootInActiveWindow
        }

    private fun search(name: String): AccessibilityNodeInfo? = root?.search { it.name == name && it.isVisibleToUser }

    private fun AccessibilityNodeInfo.search(isIt: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? =
        if (isIt(this)) this else (0..<childCount).firstNotNullOfOrNull { getChild(it)?.search(isIt) }

    /** While somebody touches the screen, Android gives no button the focus. */
    private val mode: String
        get() = if (activity.window.decorView.isInTouchMode) "touched" else "with keys"

    /** All that is on the screen, for somebody who looks for a mistake. */
    private val names: List<String>
        get() {
            val names = mutableListOf<String>()
            fun AccessibilityNodeInfo.collect() {
                name?.let { names += it }
                for (at in 0..<childCount) getChild(at)?.collect()
            }
            root?.collect()
            return names
        }

    private val AccessibilityNodeInfo.name: String?
        get() = (contentDescription ?: text)?.toString()

    /** Waits until something with this name is there. If the controls are away, it brings them back. */
    @IgnorableReturnValue
    fun awaitName(name: String, patience: Duration = 20.seconds): Rect {
        var place: Rect? = null
        await("\"$name\" on the screen", patience) {
            place = find(name)
            if (place == null) search(SHOW)?.click()
            place != null
        }
        return checkNotNull(place)
    }

    /**
     * Clicks on what has this name, as soon as it is there. A finger would be too slow for controls that are just going
     * away, and would hit the picture behind them.
     */
    fun click(name: String): Unit =
        await("a click on \"$name\"", patience = 20.seconds) {
            val button = search(name)
            if (button == null) search(SHOW)?.click()
            button?.click() == true
        }

    /** False if it has gone away in the meantime. */
    @IgnorableReturnValue
    private fun AccessibilityNodeInfo.click(): Boolean {
        // The name can be that of an icon in a button.
        val button = generateSequence(this) { it.parent }.find { it.isClickable }
        return button?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
    }

    /** Waits until nothing has this name any more. */
    fun awaitNo(name: String): Unit = await("without \"$name\"") { find(name) == null }

    fun tap(x: Float, y: Float) {
        val finger = Finger()
        finger.down(x, y)
        SystemClock.sleep(30)
        finger.up()
    }

    /** So fast that a slow device still sees two that belong together. */
    fun tapTwice(x: Float, y: Float) {
        val start = SystemClock.uptimeMillis()
        for (tap in 0..1) {
            val down = start + tap * 120
            send(MotionEvent.ACTION_DOWN, x, y, down, down, waits = false)
            send(MotionEvent.ACTION_UP, x, y, down, down + 30, waits = tap == 1)
        }
    }

    /** Two fingers that go apart, from the middle of the screen. */
    fun spread(): Unit = twoFingers(from = 0.1f, to = 0.35f)

    /** Two fingers that come together. */
    fun pinch(): Unit = twoFingers(from = 0.35f, to = 0.1f)

    /** @param from how far each finger is away from the middle, as a part of the width */
    private fun twoFingers(from: Float, to: Float) {
        val (width, height) = look().run { width.toFloat() to height.toFloat() }
        val start = SystemClock.uptimeMillis()
        val fingers = Array(2) { at -> MotionEvent.PointerProperties().apply { id = at } }
        fun send(action: Int, count: Int, away: Float) {
            val places =
                Array(2) { at ->
                    MotionEvent.PointerCoords().apply {
                        x = width * (0.5f + if (at == 0) -away else away)
                        y = height * 0.4f
                        pressure = 1f
                        size = 1f
                    }
                }
            val time = SystemClock.uptimeMillis()
            val source = InputDevice.SOURCE_TOUCHSCREEN
            inject(MotionEvent.obtain(start, time, action, count, fingers, places, 0, 0, 1f, 1f, 0, 0, source, 0))
        }
        val second = 1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT
        send(MotionEvent.ACTION_DOWN, 1, from)
        send(MotionEvent.ACTION_POINTER_DOWN or second, 2, from)
        for (step in 1..20) {
            SystemClock.sleep(10)
            send(MotionEvent.ACTION_MOVE, 2, from + (to - from) * step / 20)
        }
        send(MotionEvent.ACTION_POINTER_UP or second, 2, to)
        send(MotionEvent.ACTION_UP, 1, to)
    }

    private fun send(action: Int, x: Float, y: Float, down: Long, time: Long, waits: Boolean = true) {
        inject(MotionEvent.obtain(down, time, action, x, y, 0).apply { source = InputDevice.SOURCE_TOUCHSCREEN }, waits)
    }

    private fun inject(event: MotionEvent, waits: Boolean = true) {
        check(automation.injectInputEvent(event, waits)) { "Android does not take $event" }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> touchedSince = event.downTime
            MotionEvent.ACTION_UP,
            MotionEvent.ACTION_CANCEL -> touchedSince = null
        }
        event.recycle()
    }

    /** Turns the device. Android makes a new activity then. */
    fun turn() {
        val monitor = instrumentation.addMonitor(StageActivity::class.java.name, null, false)
        instrumentation.runOnMainSync {
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
        }
        activity = checkNotNull(monitor.waitForActivityWithTimeout(20_000)) as StageActivity
        instrumentation.removeMonitor(monitor)
        awaitPlayer()
    }

    /** How often the window is drawn during [time]. */
    fun countFrames(time: Duration): Int {
        val count = AtomicInteger()
        val listener = Window.OnFrameMetricsAvailableListener { _, _, _ -> count.incrementAndGet() }
        val handler = Handler(Looper.getMainLooper())
        instrumentation.runOnMainSync { activity.window.addOnFrameMetricsAvailableListener(listener, handler) }
        SystemClock.sleep(time.inWholeMilliseconds)
        instrumentation.runOnMainSync { activity.window.removeOnFrameMetricsAvailableListener(listener) }
        return count.get()
    }

    /** One finger on the screen. */
    inner class Finger {
        private val start = SystemClock.uptimeMillis()
        private var x = 0f
        private var y = 0f

        fun down(x: Float, y: Float): Unit = send(MotionEvent.ACTION_DOWN, x, y)

        /** Goes there in [time], as a finger does. */
        fun move(x: Float, y: Float, time: Duration = 200.milliseconds) {
            val steps = (time / 10.milliseconds).toInt()
            val (fromX, fromY) = this.x to this.y
            for (step in 1..steps) {
                SystemClock.sleep(10)
                val part = step / steps.toFloat()
                send(MotionEvent.ACTION_MOVE, fromX + (x - fromX) * part, fromY + (y - fromY) * part)
            }
        }

        fun up(): Unit = send(MotionEvent.ACTION_UP, x, y)

        private fun send(action: Int, x: Float, y: Float) {
            this.x = x
            this.y = y
            send(action, x, y, start, SystemClock.uptimeMillis())
        }
    }

    /** Presses a key. @param source such as that of a remote control */
    fun press(key: Int, source: Int = InputDevice.SOURCE_DPAD) {
        val start = SystemClock.uptimeMillis()
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            val time = SystemClock.uptimeMillis()
            val event = KeyEvent(start, time, action, key, 0, 0, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, source)
            check(automation.injectInputEvent(event, true))
        }
        SystemClock.sleep(300) // a person is no faster, and Android tells a little later where the focus is
    }

    /** What has the focus of the keys, by its name. */
    val focused: String?
        get() {
            var name: String? = null
            instrumentation.runOnMainSync {
                val nodes = activity.window.decorView.semantics?.getAllSemanticsNodes(mergingEnabled = true).orEmpty()
                val config = nodes.find { it.config.getOrNull(SemanticsProperties.Focused) == true }?.config
                name =
                    config?.getOrNull(SemanticsProperties.ContentDescription)?.first()
                        ?: config?.getOrNull(SemanticsProperties.Text)?.first()?.text
            }
            return name
        }

    /** From the app itself, because Android tells others late, and not always, where the focus is. */
    private val View.semantics: SemanticsOwner?
        get() =
            when (this) {
                is ViewRootForTest -> semanticsOwner
                is ViewGroup -> (0..<childCount).firstNotNullOfOrNull { getChildAt(it).semantics }
                else -> null
            }

    /** What the display shows, with the pictures of the film. */
    fun look(): Bitmap {
        val display = checkNotNull(automation.takeScreenshot())
        return checkNotNull(display.copy(Bitmap.Config.ARGB_8888, false))
    }

    companion object {
        /** The names of the picture itself, without and with controls. */
        const val SHOW = "Show playback controls"
        const val HIDE = "Hide playback controls"
    }
}
