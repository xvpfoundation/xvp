package com.xvpfoundation.xvp.test

import androidx.compose.runtime.Immutable
import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.Metadata
import com.xvpfoundation.xvp.Tracks
import com.xvpfoundation.xvp.VideoSize
import com.xvpfoundation.xvp.XvpException
import java.util.Objects
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes

/** What an item is in a [PlayerSimulation]. */
@Immutable
public class SimulatedMedia(
    /** Null for a live stream. */
    public val duration: Duration? = 10.minutes,
    /** How long it takes until the first picture. */
    public val loadsIn: Duration = 100.milliseconds,
    /** What there is to choose from. The current ones in it are chosen first, unless the preferences want others. */
    public val tracks: Tracks = Tracks(),
    /** What the file says about itself. What the app says in its `Media` comes first. */
    public val metadata: Metadata = Metadata(),
    chapters: List<Chapter> = emptyList(),
    /** The size of the pictures. Null for sound alone. */
    public val videoSize: VideoSize? = VideoSize(1920, 1080),
    /** Fails with this instead of getting ready. */
    public val error: XvpException? = null,
) {
    /** The chapters of the file. If the `Media` of the app has some, those count. */
    public val chapters: List<Chapter> = chapters.toList()

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is SimulatedMedia &&
                duration == other.duration &&
                loadsIn == other.loadsIn &&
                tracks == other.tracks &&
                metadata == other.metadata &&
                chapters == other.chapters &&
                videoSize == other.videoSize &&
                error == other.error

    override fun hashCode(): Int = Objects.hash(duration, loadsIn, tracks, metadata, chapters, videoSize, error)

    override fun toString(): String =
        "SimulatedMedia(duration=$duration, loadsIn=$loadsIn, tracks=$tracks, metadata=$metadata, " +
            "chapters=${chapters.size}, videoSize=$videoSize, error=$error)"
}
