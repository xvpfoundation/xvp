package com.xvpfoundation.xvp.android

import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.ui.R as XvpR
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The whole app with the real engine, as somebody uses it. */
@RunWith(AndroidJUnit4::class)
class FilmTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val app = ApplicationProvider.getApplicationContext<PlayerApplication>()
    private val players = mutableListOf<XvpPlayer>()

    /** Waits until pictures come that were not there before. */
    private fun assertPlaysOn(where: String) {
        val player = players.single()
        val before = rule.runOnUiThread { player.statistics().shownPictures }
        rule.waitUntil("plays $where", 15_000) {
            rule.runOnUiThread {
                assertEquals(null, player.state.value.error)
                player.state.value.isPlaying && player.statistics().shownPictures > before + 20
            }
        }
    }

    private fun turnTo(orientation: Int, request: Int) {
        rule.activity.requestedOrientation = request
        rule.waitUntil("the device turns", 10_000) { rule.activity.resources.configuration.orientation == orientation }
    }

    /** The buttons over the film go away by themselves, and one tap brings them back. */
    private fun clickOverFilm(label: Int) {
        val hidden = rule.onAllNodesWithContentDescription(app.getString(XvpR.string.xvp_show_controls))
        if (hidden.fetchSemanticsNodes().isNotEmpty()) hidden.onFirst().performClick()
        rule.onNodeWithContentDescription(app.getString(label)).performClick()
    }

    @Test
    fun aFilmPlaysOnWhileTheDeviceTurnsAndInASmallWindow() {
        val newPlayer = app.newPlayer
        app.newPlayer = { context -> newPlayer(context).also(players::add) }
        app.library.entries.value.forEach(app.library::remove) // what somebody has played here before

        rule.onAllNodes(hasText("Night Signal") and hasClickAction()).onFirst().performClick()
        rule.waitUntil("the film opens", 10_000) { players.isNotEmpty() }
        assertPlaysOn("at first")

        val details = rule.onNodeWithText(app.getString(R.string.add_subtitles))
        turnTo(Configuration.ORIENTATION_LANDSCAPE, ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE)
        assertPlaysOn("on its side")
        details.assertDoesNotExist() // or a phone has no room for the film
        turnTo(Configuration.ORIENTATION_PORTRAIT, ActivityInfo.SCREEN_ORIENTATION_PORTRAIT)
        assertPlaysOn("upright")
        details.assertExists()
        rule.activityRule.scenario.recreate() // as for a new language
        assertPlaysOn("in a new activity")

        clickOverFilm(R.string.small_window)
        rule.waitUntil("the window gets small", 10_000) { rule.activity.isInPictureInPictureMode }
        assertPlaysOn("in the small window")
        app.startActivity(
            Intent(app, MainActivity::class.java).setAction(Intent.ACTION_MAIN).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        )
        rule.waitUntil("the window gets large", 10_000) { !rule.activity.isInPictureInPictureMode }
        assertPlaysOn("in the large window again")

        clickOverFilm(XvpR.string.xvp_back)
        rule.waitUntil("home shows where it was", 10_000) { app.library.entries.value.first().fraction != null }
        assertEquals("Night Signal", app.library.entries.value.first().media.title)
        assertNotNull(app.library.entries.value.first().duration)
        rule.waitUntil("the player is closed", 10_000) { players.single().state.value.media == null }
    }
}
