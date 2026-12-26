package com.xvpfoundation.xvp.ui

import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.Track
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.test.SimulatedMedia
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent

/** Lets [time] pass, with all that comes at its end. */
@OptIn(ExperimentalCoroutinesApi::class)
internal fun TestScope.wait(time: Duration) {
    advanceTimeBy(time)
    runCurrent()
}

/** What the tests play. */
internal object Films {
    val house =
        Media(
            uri = "https://example.com/house.mp4",
            title = "The house at the river",
            artist = "Season 1, episode 3",
            markers = listOf(Marker(MarkerKind.Intro, 30.seconds, 90.seconds)),
        )

    val river = Media("https://example.com/river.mp4", title = "River", artist = "Live from the bridge")

    val tracks =
        Tracks(
            video =
                listOf(
                    Track.Video("v1", size = VideoSize(1920, 1080)),
                    Track.Video("v2", size = VideoSize(1280, 720)),
                    Track.Video("v3", size = VideoSize(640, 360)),
                ),
            audio =
                listOf(
                    Track.Audio("a1", language = "en", channels = 6),
                    Track.Audio("a2", language = "de"),
                    Track.Audio("a3", language = "en", isDescription = true),
                ),
            subtitles =
                listOf(
                    Track.Subtitles("s1", language = "en", isCaptions = true),
                    Track.Subtitles("s2", language = "ar"),
                    Track.Subtitles("s3", language = "de"),
                    Track.Subtitles("s4", language = "de", isForced = true),
                ),
            currentVideo = Track.Video("v1", size = VideoSize(1920, 1080)),
            currentAudio = Track.Audio("a1", language = "en", channels = 6),
        )

    val chapters =
        listOf(
            Chapter("Arrival", Duration.ZERO, 2.minutes),
            Chapter("The letter", 2.minutes, 5.minutes),
            Chapter("Night on the river", 5.minutes, 10.minutes),
        )

    val film = SimulatedMedia(tracks = tracks, chapters = chapters)
}
