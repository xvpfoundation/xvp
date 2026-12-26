package com.xvpfoundation.xvp.android

import android.content.Intent
import android.content.res.Configuration
import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.GradientDrawable
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.test.PlayerSimulation
import com.xvpfoundation.xvp.test.SimulatedMedia
import java.io.File
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.TestScope
import org.junit.rules.TestRule
import org.junit.runner.Description
import org.junit.runners.model.Statement

/** The app on the JVM. Its players are real ones on a simulated engine, with the clock of the test. */
class Stage : TestRule {
    val rule = createAndroidComposeRule<ComponentActivity>()
    private val app = ApplicationProvider.getApplicationContext<PlayerApplication>()
    val library by lazy { Library(app, Dispatchers.Unconfined) }
    var downloads = app.downloads // nothing loads here, because no job of Android runs

    /** One for each player that the app has made. */
    val simulations = mutableListOf<PlayerSimulation>()
    val player: XvpPlayer
        get() = simulations.last().player

    /** Why nothing plays. Null if all is well. */
    var problem: XvpException? = null

    private val scope by lazy { TestScope(rule.mainClock.scheduler) }

    fun newPlayer(): XvpPlayer {
        simulations += PlayerSimulation(scope, app::hear, ::film)
        return player
    }

    /** What every item is here. Files with subtitles of their own come behind the others, as in the real engine. */
    private fun film(media: Media): SimulatedMedia {
        val own = media.subtitles.map { Track.Subtitles(it.uri, it.label, language = it.language) }
        val video = listOf(1080, 720, 360).map { Track.Video("$it", size = VideoSize(it * 16 / 9, it)) }
        val audio = listOf(Track.Audio("a1", language = "en", channels = 6), Track.Audio("a2", language = "ar"))
        val subtitles = listOf(Track.Subtitles("s1", language = "en"), Track.Subtitles("s2", language = "ar")) + own
        val tracks = Tracks(video, audio, subtitles, currentVideo = video[0], currentAudio = audio[0])
        val chapters = listOf(Chapter("Three notes", 0.seconds), Chapter("The keeper", 2.minutes), Chapter("Home", 5.minutes))
        return SimulatedMedia(duration = 10.minutes, tracks = tracks, chapters = chapters, error = problem)
    }

    fun show(sent: Intent? = null) = rule.setContent { Shown(sent) }

    @Composable
    fun Shown(sent: Intent? = null) = AppTheme { App(library, downloads, sent) { newPlayer() } }

    fun goBack() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        wait(1.seconds)
    }

    /** Lets [time] pass, after what the test has changed can be seen. */
    fun wait(time: Duration) {
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(time.inWholeMilliseconds)
        rule.waitForIdle()
    }

    /** Keeps what one sees now for somebody who looks at it, in the folder that `XVP_SCREENSHOTS` names. */
    fun save(name: String) {
        val folder = System.getenv("XVP_SCREENSHOTS") ?: return
        val root = rule.activity.findViewById<View>(android.R.id.content)
        val picture = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        rule.runOnUiThread {
            root.surfaces().forEach { it.background = GradientDrawable(GradientDrawable.Orientation.TL_BR, sunset) }
            root.draw(Canvas(picture))
        }
        File(folder).mkdirs()
        File(folder, "$name.png").outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun View.surfaces(): List<SurfaceView> =
        when (this) {
            is SurfaceView -> listOf(this)
            is ViewGroup -> (0..<childCount).flatMap { getChildAt(it).surfaces() }
            else -> emptyList()
        }

    override fun apply(base: Statement, description: Description): Statement {
        val test = statement {
            try {
                base.evaluate()
            } finally {
                scope.backgroundScope.cancel() // a film that plays would keep the test busy for ever
            }
        }
        return statement {
            val mode = Resources.getSystem().configuration.uiMode and Configuration.UI_MODE_TYPE_MASK
            // A TV has no touch screen, so there one always sees where the focus is.
            InstrumentationRegistry.getInstrumentation().setInTouchMode(mode != Configuration.UI_MODE_TYPE_TELEVISION)
            rule.apply(test, description).evaluate()
        }
    }

    private fun statement(run: () -> Unit) =
        object : Statement() {
            override fun evaluate() = run()
        }

    private companion object {
        val sunset = intArrayOf(0xFFFFE0B0.toInt(), 0xFFE08050.toInt(), 0xFF204060.toInt())
    }
}
