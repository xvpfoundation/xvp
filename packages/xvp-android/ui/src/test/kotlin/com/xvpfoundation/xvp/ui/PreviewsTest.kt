package com.xvpfoundation.xvp.ui

import androidx.compose.ui.graphics.ImageBitmap
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
class PreviewsTest {
    private val finger = MutableStateFlow<Float?>(null)
    private val asked = mutableListOf<Float>()

    /** Pictures that are as wide as their place in hundredths. */
    private fun TestScope.previews(time: Duration, isThere: () -> Boolean = { true }): Previews {
        val previews = Previews {
            asked += it
            delay(time)
            if (isThere()) ImageBitmap((it * 100).toInt(), 1) else null
        }
        backgroundScope.launch { previews.follow(finger) }
        runCurrent()
        return previews
    }

    private fun TestScope.pass(time: Duration) {
        advanceTimeBy(time)
        runCurrent()
    }

    @Test
    fun aFingerGetsItsPicture() = runTest {
        val previews = previews(100.milliseconds)
        finger.value = 0.5f
        pass(100.milliseconds)
        assertEquals(50, previews.picture?.width)
        finger.value = null
        pass(1.milliseconds)
        assertNull(previews.picture)
        pass(1.seconds)
        assertEquals(listOf(0.5f), asked)
    }

    @Test
    fun aFingerThatMovesGetsThoseThatComeSoon() = runTest {
        val previews = previews(200.milliseconds)
        val seen = mutableSetOf<Int>()
        for (step in 10..60) {
            finger.value = step / 100f
            pass(20.milliseconds)
            previews.picture?.let { seen += it.width }
        }
        assertEquals(5, seen.size, "$seen")
        pass(400.milliseconds)
        assertEquals(60, previews.picture?.width)
    }

    /** Where each picture takes longer than a finger rests, the next question would always end the one before. */
    @Test
    fun aFingerThatMovesGetsPicturesAlsoOnASlowDevice() = runTest {
        val previews = previews(900.milliseconds)
        val seen = mutableSetOf<Int>()
        for (step in 10..99) {
            finger.value = step / 100f
            pass(50.milliseconds)
            previews.picture?.let { seen += it.width }
        }
        assertTrue(seen.size >= 4, "$seen")
    }

    @Test
    fun aPictureThatTakesLongKeepsAFingerThatRestsNotWaiting() = runTest {
        val previews = previews(5.seconds)
        finger.value = 0.1f
        pass(20.milliseconds)
        finger.value = 0.2f
        pass(300.milliseconds)
        assertEquals(listOf(0.1f, 0.2f), asked)
        pass(5.seconds)
        assertEquals(20, previews.picture?.width)
    }

    /** That is how the engine answers when a busy device has decoded nothing in time. */
    @Test
    fun aFingerThatRestsGetsItsPictureAlsoIfItDoesNotComeAtOnce() = runTest {
        var isThere = false
        val previews = previews(2.seconds) { isThere }
        finger.value = 0.5f
        pass(5.seconds)
        assertNull(previews.picture)
        isThere = true
        pass(4.seconds)
        assertEquals(50, previews.picture?.width)
        val count = asked.size
        pass(10.seconds)
        assertEquals(count, asked.size)
    }
}
