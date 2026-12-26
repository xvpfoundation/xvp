package com.xvpfoundation.xvp.android

import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import com.xvpfoundation.xvp.Media
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Every screen on every device, for a person who looks at the pictures. The test only sees that nothing fails. */
@RunWith(RobolectricTestRunner::class)
class GalleryTest {
    @get:Rule val stage = Stage()
    private val rule = stage.rule

    private fun showAll(device: String) {
        runBlocking {
            stage.library.add(listOf(Media("https://example.com/river.mp4", title = "River", artist = "Season 1")))
            stage.library.save("https://example.com/river.mp4", 4.minutes, 10.minutes)
        }
        stage.downloads.add(Media("https://example.com/lake.mp4", title = "Lake"))
        stage.show()
        stage.wait(1.seconds)
        stage.save("$device-home")
        rule.onNodeWithText("Open address").performClick()
        stage.wait(1.seconds)
        stage.goBack()
        rule.onNode(hasScrollToNodeAction()).performScrollToNode(hasText("Night Signal"))
        rule.onNodeWithText("Night Signal").performClick()
        stage.wait(1.seconds)
        stage.player.pause()
        stage.player.seekTo(130.seconds)
        stage.wait(1.seconds)
        stage.save("$device-player")
        if (rule.onAllNodes(hasText("Statistics")).fetchSemanticsNodes().isEmpty()) {
            val button = rule.onNodeWithContentDescription("Details")
            if (rule.onAllNodes(hasScrollToNodeAction()).fetchSemanticsNodes().isEmpty()) button.performClick()
        }
        stage.wait(1.seconds)
        stage.save("$device-details")
        rule.onNode(hasScrollToNodeAction()).performScrollToNode(hasText("Statistics"))
        stage.wait(1.seconds)
        stage.save("$device-statistics")
    }

    @Test @Config(qualifiers = "w411dp-h891dp-port-notnight-xhdpi") fun phone() = showAll("phone")

    @Test @Config(qualifiers = "w411dp-h891dp-port-night-xhdpi") fun phoneAtNight() = showAll("phone-night")

    @Test @Config(qualifiers = "w891dp-h411dp-land-night-xhdpi") fun phoneOnItsSide() = showAll("phone-side")

    @Test @Config(qualifiers = "w673dp-h841dp-port-notnight-hdpi") fun openFoldable() = showAll("foldable")

    @Test @Config(qualifiers = "w1280dp-h800dp-land-notnight-hdpi") fun tablet() = showAll("tablet")

    @Test @Config(qualifiers = "w1280dp-h800dp-land-night-hdpi") fun tabletAtNight() = showAll("tablet-night")

    @Test @Config(qualifiers = "w960dp-h540dp-land-television-night-xhdpi") fun tv() = showAll("tv")
}
