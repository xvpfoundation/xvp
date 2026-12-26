package com.xvpfoundation.xvp

import android.media.AudioDeviceInfo
import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration

/**
 * Everything about a player that changes in steps, all of one moment. It changes a few times a minute, so a whole
 * screen can read it. What moves all the time is in [Progress].
 *
 * The player makes it. The constructor is there for previews and tests of your screens.
 */
@Immutable
public class PlayerState(
    /** What the player does, or why it does nothing. */
    public val status: PlaybackStatus = PlaybackStatus.Idle,
    /** What plays, what came before it and what comes next. */
    public val queue: PlaybackQueue = PlaybackQueue(),
    /** Title and picture of the item: what [Media] says, and what the file says where [Media] is silent. */
    public val metadata: Metadata = Metadata(),
    /** How long the media is. Null for a live stream, and until it is known. For a bar use [Progress.range]. */
    public val duration: Duration? = null,
    /** Whether the item is a live stream. False until that is known. */
    public val isLive: Boolean = false,
    /** Whether the first picture or sound of the item is there. Show a poster until then. */
    public val isReady: Boolean = false,
    /** Whether the last seek or step is still under way. */
    public val isSeeking: Boolean = false,
    /**
     * The shape of the video. It stays the same when the quality changes, so a layout can rest on it. Null for sound
     * alone, and until it is known. When an item follows by itself, the last picture of the one before stays for a
     * moment, and until then this is its shape.
     */
    public val videoSize: VideoSize? = null,
    /** What there is to choose from in the item, and what is chosen. Empty until that is known. */
    public val tracks: Tracks = Tracks(),
    chapters: List<Chapter> = emptyList(),
    /** The ad on the screen. [Progress.adPosition] says how far it is. */
    public val ad: Ad? = null,
    speed: Float = 1f,
    volume: Float = 1f,
    /** Whether the sound is off, see [XvpPlayer.setMuted]. */
    public val isMuted: Boolean = false,
    /** The part that repeats, see [XvpPlayer.setRepeatedRange]. */
    public val repeatedRange: ClosedRange<Duration>? = null,
    /** How much later the sound plays, see [XvpPlayer.setAudioDelay]. */
    public val audioDelay: Duration = Duration.ZERO,
    /** The device from [XvpPlayer.setAudioDevice] while it is there. Null while Android chooses. */
    public val audioDevice: AudioDeviceInfo? = null,
    /** How much later subtitles appear, see [XvpPlayer.setSubtitleDelay]. */
    public val subtitleDelay: Duration = Duration.ZERO,
    /** What the player chooses languages and qualities by. Save it to remember what the viewer likes. */
    public val preferences: PlaybackPreferences = PlaybackPreferences(),
    /** How the sound sounds, see [XvpPlayer.updateAudioEffects]. */
    public val audioEffects: AudioEffects = AudioEffects(),
) {
    /** The parts of the item that have a name, in their order. */
    public val chapters: List<Chapter> = chapters.frozen()

    /** The speed that was set. Catching up with a live stream does not show here. */
    public val speed: Float = speed.checked("speed")

    /** The volume that was set, from 0 to 1. It stays the same while [isMuted]. */
    public val volume: Float = volume.checked("volume")

    /** The item that is open. */
    public val media: Media?
        get() = queue.current

    /** Whether the clock runs, or stands still only for the moment of a seek. False while it waits for media. */
    public val isPlaying: Boolean
        get() = status == PlaybackStatus.Playing

    /** Whether the viewer waits for media. Show a spinner. */
    public val isWaiting: Boolean
        get() =
            when (status) {
                PlaybackStatus.Loading,
                PlaybackStatus.Buffering,
                is PlaybackStatus.Reconnecting -> true
                else -> false
            }

    /** What one button for both shows: "pause" if true, "play" if false. */
    public val canPause: Boolean
        get() = isPlaying || isWaiting

    /** Why the item cannot be played. Null if nothing has failed. */
    public val error: XvpException?
        get() = (status as? PlaybackStatus.Failed)?.error

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is PlayerState &&
                status == other.status &&
                queue == other.queue &&
                metadata == other.metadata &&
                duration == other.duration &&
                isLive == other.isLive &&
                isReady == other.isReady &&
                isSeeking == other.isSeeking &&
                videoSize == other.videoSize &&
                tracks == other.tracks &&
                chapters == other.chapters &&
                ad == other.ad &&
                speed == other.speed &&
                volume == other.volume &&
                isMuted == other.isMuted &&
                repeatedRange == other.repeatedRange &&
                audioDelay == other.audioDelay &&
                audioDevice == other.audioDevice &&
                subtitleDelay == other.subtitleDelay &&
                preferences == other.preferences &&
                audioEffects == other.audioEffects

    override fun hashCode(): Int =
        Objects.hash(
            status,
            queue,
            metadata,
            duration,
            isLive,
            isReady,
            isSeeking,
            videoSize,
            tracks,
            chapters,
            ad,
            speed,
            volume,
            isMuted,
            repeatedRange,
            audioDelay,
            audioDevice,
            subtitleDelay,
            preferences,
            audioEffects,
        )

    override fun toString(): String =
        "PlayerState(status=$status, isReady=$isReady, isSeeking=$isSeeking, duration=$duration, isLive=$isLive, " +
            "queue=$queue, metadata=$metadata, videoSize=$videoSize, tracks=$tracks, chapters=${chapters.size}, " +
            "ad=$ad, speed=$speed, volume=$volume, isMuted=$isMuted, repeatedRange=$repeatedRange, " +
            "audioDelay=$audioDelay, audioDevice=${audioDevice?.id}, subtitleDelay=$subtitleDelay, " +
            "preferences=$preferences, audioEffects=$audioEffects)"
}
