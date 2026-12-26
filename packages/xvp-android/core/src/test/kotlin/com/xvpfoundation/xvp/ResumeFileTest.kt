package com.xvpfoundation.xvp

import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.test.runTest
import org.junit.Rule
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class ResumeFileTest {

    @get:Rule val folder = TemporaryFolder()

    private val file by lazy { File(folder.root, "places") }

    @Test
    fun placesAreThereAgainAfterARestart() {
        ResumeFile(file)["a"] = 5.minutes + 1.nanoseconds
        ResumeFile(file)["b"] = 6.minutes
        val places = ResumeFile(file)
        assertEquals(5.minutes + 1.nanoseconds, places["a"])
        assertEquals(6.minutes, places["b"])
        assertNull(places["c"])
    }

    @Test
    fun whatWasSeenToItsEndIsForgotten() {
        ResumeFile(file)["a"] = 5.minutes
        ResumeFile(file)["a"] = null
        assertNull(ResumeFile(file)["a"])
    }

    /** The one that nobody has touched for the longest time goes first. */
    @Test
    fun itKeepsTheLastThousand() {
        val places = ResumeFile(file)
        for (number in 0..999) places["$number"] = number.seconds
        places["0"] = 1.minutes
        places["1000"] = 2.minutes
        for (now in listOf(places, ResumeFile(file))) {
            assertEquals(1.minutes, now["0"])
            assertNull(now["1"])
            assertEquals(2.seconds, now["2"])
            assertEquals(2.minutes, now["1000"])
        }
    }

    /** An ID is often an address, and some of them have a token. */
    @Test
    fun theFileSaysNothingAboutWhatSomebodyHasSeen() {
        ResumeFile(file)["https://example.com/film?token=secret"] = 5.minutes
        assertFalse("example" in file.readBytes().decodeToString())
        assertEquals(8 + 24, file.length().toInt())
    }

    @Test
    fun aDamagedFileIsAnEmptyOne() {
        val lines = ArrayList<String>()
        withLogger({ _, message, _ -> lines += message }) {
            ResumeFile(file)["a"] = 5.minutes
            val good = file.readBytes()
            for (bad in listOf(byteArrayOf(), good.copyOf(3), good.copyOf(20), byteArrayOf(1, 2, 3, 4) + good)) {
                file.writeBytes(bad)
                val places = ResumeFile(file)
                assertNull(places["a"])
                places["a"] = 6.minutes
                assertEquals(6.minutes, ResumeFile(file)["a"])
            }
            // It says that there are more places than there are bytes.
            file.writeBytes(good.copyOf(4) + byteArrayOf(127, -1, -1, -1) + good.drop(8))
            assertEquals(5.minutes, ResumeFile(file)["a"])
        }
        assertTrue(lines.isNotEmpty())
    }

    @Test
    fun allPlayersOfAnAppWriteTheSameFile() = runTest {
        assertSame(ResumeFile.at(file), ResumeFile.at(File(file.path)))
        val context = RuntimeEnvironment.getApplication()
        ResumeStore.onDisk(context).save("a", 5.minutes, duration = null)
        assertEquals(5.minutes, ResumeStore.onDisk(context).load("a"))
        assertTrue(File(context.filesDir, "xvp-resume").exists())
    }

    /** While it plays, the place is saved again and again. Without a change nothing is written. */
    @Test
    fun theSamePlaceIsNotWrittenTwice() {
        val places = ResumeFile(file)
        places["a"] = 5.minutes
        assertTrue(file.delete())
        places["a"] = 5.minutes
        places["b"] = null
        assertFalse(file.exists())
    }
}
