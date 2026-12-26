package com.xvpfoundation.xvp

import android.content.Intent
import android.os.ParcelFileDescriptor
import android.view.Surface
import android.view.SurfaceHolder
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assume.assumeTrue
import org.junit.rules.ExternalResource

/** A screen of this app, with a place for the pictures of one player. */
class StageRule : ExternalResource() {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    private var current: StageActivity? = null

    val activity: StageActivity
        get() = checkNotNull(current) { "There is a stage only within a test" }

    override fun before() {
        // The tests look at the display, and nothing should move there.
        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION
        val intent = Intent(instrumentation.context, StageActivity::class.java).addFlags(flags)
        current = instrumentation.startActivitySync(intent) as StageActivity
    }

    /** Shows the pictures of [player] from now on, whenever there is a place for them. */
    internal fun show(player: TestPlayer): Unit = instrumentation.runOnMainSync {
        activity.onSurface = { player.engine.show(it?.surface) }
        activity.view.holder.surface?.takeIf(Surface::isValid)?.let(player.engine::show)
    }

    /** The same for a player of the API. Every call adds a place. */
    internal fun show(player: XvpPlayer): VideoOutput {
        val output = player.addOutput()
        instrumentation.runOnMainSync {
            activity.onSurface = { output.follow(it) }
            activity.view.holder.takeIf { it.surface?.isValid == true }?.let { output.follow(it) }
        }
        return output
    }

    private fun VideoOutput.follow(holder: SurfaceHolder?) {
        if (holder == null) return clearSurface()
        val place = holder.surfaceFrame
        setSurface(holder.surface, place.width(), place.height())
    }

    /** The viewer goes to another app. */
    fun leave() {
        val _ = shell("input keyevent KEYCODE_HOME")
    }

    /** And comes back. */
    fun comeBack(): Unit =
        activity.startActivity(
            Intent(activity, StageActivity::class.java).addFlags(
                Intent.FLAG_ACTIVITY_REORDER_TO_FRONT or Intent.FLAG_ACTIVITY_NO_ANIMATION
            )
        )

    override fun after() {
        instrumentation.runOnMainSync(activity::finish)
        current = null
    }
}

/** Does what `adb shell` does, and gives what that says. */
internal fun shell(command: String): String {
    val answer = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
    return ParcelFileDescriptor.AutoCloseInputStream(answer).use { it.readBytes().decodeToString() }
}

/** Does it as root. Emulators allow that. Whoever tests on another device misses the tests that need it. */
@IgnorableReturnValue
internal fun rootShell(command: String): String {
    assumeTrue("This needs root", "uid=0" in shell("su 0 id"))
    return shell("su 0 $command")
}
