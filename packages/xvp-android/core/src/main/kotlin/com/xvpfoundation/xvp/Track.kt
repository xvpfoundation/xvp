package com.xvpfoundation.xvp

import android.content.Context
import androidx.compose.runtime.Immutable
import java.util.Objects

/** Something that a viewer can choose. The list is complete, so a `when` needs no `else`. */
@Immutable
public sealed class Track {

    /** Names it within its item, also after a new connection. */
    public abstract val id: String

    /** A name from the media, such as "Director's commentary". Null if it has none. */
    public abstract val label: String?

    /** Such as `video/hevc`. Null if the media does not say. */
    public abstract val mimeType: String?

    /** A name for a menu in the language of the device, such as "1080p HDR" or "English, 5.1". */
    public fun displayName(context: Context): String = TrackNames(context).name(this)

    /** A quality of the picture. */
    @Immutable
    public class Video(
        override val id: String,
        override val label: String? = null,
        override val mimeType: String? = null,
        /** How large the pictures of this quality are. Null if the media does not say. */
        public val size: VideoSize? = null,
        frameRate: Float? = null,
        /** Bits per second. */
        public val bitrate: Long? = null,
        /** The range of brightness and color. [DynamicRange.Sdr] also if the media does not say. */
        public val dynamicRange: DynamicRange = DynamicRange.Sdr,
    ) : Track() {

        /** Pictures per second. */
        public val frameRate: Float? = frameRate?.checked("frameRate")

        override fun equals(other: Any?): Boolean =
            this === other ||
                other is Video &&
                    id == other.id &&
                    label == other.label &&
                    mimeType == other.mimeType &&
                    size == other.size &&
                    frameRate == other.frameRate &&
                    bitrate == other.bitrate &&
                    dynamicRange == other.dynamicRange

        override fun hashCode(): Int = Objects.hash(id, label, mimeType, size, frameRate, bitrate, dynamicRange)

        override fun toString(): String =
            "Video(id=${printed(id)}, label=$label, mimeType=$mimeType, size=$size, frameRate=$frameRate, " +
                "bitrate=$bitrate, dynamicRange=$dynamicRange)"
    }

    /** Sound in one language. */
    @Immutable
    public class Audio(
        override val id: String,
        override val label: String? = null,
        override val mimeType: String? = null,
        /** Such as "de" or "pt-BR". Null if the media does not say. */
        public val language: String? = null,
        /** How many channels it has: 2 for stereo, 6 for 5.1. Null if the media does not say. */
        public val channels: Int? = null,
        /** Bits per second. */
        public val bitrate: Long? = null,
        /** Also says what can be seen, for viewers who cannot see it. */
        public val isDescription: Boolean = false,
        /** A machine made it, such as a voice that nobody spoke, as the stream says. */
        public val isMachineGenerated: Boolean = false,
        /** Translated from the language of the film, as the stream says. */
        public val isTranslation: Boolean = false,
    ) : Track() {

        override fun equals(other: Any?): Boolean =
            this === other ||
                other is Audio &&
                    id == other.id &&
                    label == other.label &&
                    mimeType == other.mimeType &&
                    language == other.language &&
                    channels == other.channels &&
                    bitrate == other.bitrate &&
                    isDescription == other.isDescription &&
                    isMachineGenerated == other.isMachineGenerated &&
                    isTranslation == other.isTranslation

        override fun hashCode(): Int =
            Objects.hash(
                id,
                label,
                mimeType,
                language,
                channels,
                bitrate,
                isDescription,
                isMachineGenerated,
                isTranslation,
            )

        override fun toString(): String =
            "Audio(id=${printed(id)}, label=$label, mimeType=$mimeType, language=$language, channels=$channels, " +
                "bitrate=$bitrate, isDescription=$isDescription, isMachineGenerated=$isMachineGenerated, " +
                "isTranslation=$isTranslation)"
    }

    /** Subtitles in one language, from the media or from a [SubtitleFile]. */
    @Immutable
    public class Subtitles(
        override val id: String,
        override val label: String? = null,
        override val mimeType: String? = null,
        /** Such as "de" or "pt-BR". Null if the media does not say. */
        public val language: String? = null,
        /** For everybody, also while subtitles are off, such as the words of an alien. */
        public val isForced: Boolean = false,
        /** Also says what can be heard, for viewers who cannot hear it. */
        public val isCaptions: Boolean = false,
        /** A machine wrote them, as the stream says. */
        public val isMachineGenerated: Boolean = false,
        /** Translated from the language of the film, as the stream says. */
        public val isTranslation: Boolean = false,
    ) : Track() {

        override fun equals(other: Any?): Boolean =
            this === other ||
                other is Subtitles &&
                    id == other.id &&
                    label == other.label &&
                    mimeType == other.mimeType &&
                    language == other.language &&
                    isForced == other.isForced &&
                    isCaptions == other.isCaptions &&
                    isMachineGenerated == other.isMachineGenerated &&
                    isTranslation == other.isTranslation

        override fun hashCode(): Int =
            Objects.hash(id, label, mimeType, language, isForced, isCaptions, isMachineGenerated, isTranslation)

        override fun toString(): String =
            "Subtitles(id=${printed(id)}, label=$label, mimeType=$mimeType, language=$language, isForced=$isForced, " +
                "isCaptions=$isCaptions, isMachineGenerated=$isMachineGenerated, isTranslation=$isTranslation)"
    }
}

/** What there is to choose from, and what is chosen. Choose with `XvpPlayer.select…`. */
@Immutable
public class Tracks(
    video: List<Track.Video> = emptyList(),
    audio: List<Track.Audio> = emptyList(),
    subtitles: List<Track.Subtitles> = emptyList(),
    /** The quality on the screen. It can follow [selectedVideo] some seconds later. */
    public val currentVideo: Track.Video? = null,
    /** The quality that was chosen. Null while the player chooses, which a menu shows as "Auto". */
    public val selectedVideo: Track.Video? = null,
    /** The sound that plays. */
    public val currentAudio: Track.Audio? = null,
    /** Null for none. While subtitles are off, it can still be forced ones. */
    public val currentSubtitles: Track.Subtitles? = null,
    /** The second language, see [XvpPlayer.selectSecondSubtitles]. */
    public val secondSubtitles: Track.Subtitles? = null,
    unsupported: List<Track> = emptyList(),
) {
    /** The best quality first. */
    public val video: List<Track.Video> = video.frozen()

    /** In the order of the media. */
    public val audio: List<Track.Audio> = audio.frozen()

    /** Also the forced ones, which a menu leaves out. */
    public val subtitles: List<Track.Subtitles> = subtitles.frozen()

    /** What nothing on this device can decode. If the sound is here, the film plays without it. */
    public val unsupported: List<Track> = unsupported.frozen()

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is Tracks &&
                video == other.video &&
                audio == other.audio &&
                subtitles == other.subtitles &&
                currentVideo == other.currentVideo &&
                selectedVideo == other.selectedVideo &&
                currentAudio == other.currentAudio &&
                currentSubtitles == other.currentSubtitles &&
                secondSubtitles == other.secondSubtitles &&
                unsupported == other.unsupported

    override fun hashCode(): Int =
        Objects.hash(
            video,
            audio,
            subtitles,
            currentVideo,
            selectedVideo,
            currentAudio,
            currentSubtitles,
            secondSubtitles,
            unsupported,
        )

    /** Says only how many there are, because a film can have fifty. */
    override fun toString(): String =
        "Tracks(video=${video.size}, audio=${audio.size}, subtitles=${subtitles.size}, currentVideo=$currentVideo, " +
            "selectedVideo=$selectedVideo, currentAudio=$currentAudio, currentSubtitles=$currentSubtitles, " +
            "secondSubtitles=$secondSubtitles, unsupported=${unsupported.size})"
}

/** The range of brightness and color. More can come, so a `when` needs an `else`. */
@JvmInline
public value class DynamicRange private constructor(private val name: String) {

    override fun toString(): String = name

    public companion object {
        /** The usual one, as on every screen. */
        public val Sdr: DynamicRange = DynamicRange("Sdr")

        /** HDR as television sends it. */
        public val Hlg: DynamicRange = DynamicRange("Hlg")
        /** HDR with the brightness curve PQ. */
        public val Hdr10: DynamicRange = DynamicRange("Hdr10")
        /** Dolby Vision, for a track whose codec says so, such as `dvh1`. */
        public val DolbyVision: DynamicRange = DynamicRange("DolbyVision")
    }
}
