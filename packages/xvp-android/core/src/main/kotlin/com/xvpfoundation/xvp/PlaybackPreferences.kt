package com.xvpfoundation.xvp

import android.os.Parcel
import android.os.Parcelable
import androidx.compose.runtime.Immutable
import java.util.Objects
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/**
 * What a player chooses by. A viewer who picks a language changes it, see [XvpPlayer.selectAudio]. So save
 * [PlayerState.preferences] if you want to remember that, and give it to the next player. With `SharedPreferences`:
 * ```
 * settings.edit { putString("playback", player.state.value.preferences.encode()) }
 * val preferences = PlaybackPreferences.decode(settings.getString("playback", null)) ?: PlaybackPreferences()
 * ```
 * It also fits into a `Bundle`, but those bytes may change with each release.
 */
@Immutable
public class PlaybackPreferences(
    audioLanguages: List<String> = emptyList(),
    /** Which subtitles appear when nobody chooses. By default the settings of the device decide. */
    public val subtitles: SubtitlePreference = SubtitlePreference.System,
    /** Prefers sound that also says what can be seen. A setting of the device can ask for it as well. */
    public val prefersAudioDescription: Boolean = false,
    /** No picture with more lines than this, unless there is no smaller one. Null for no limit. */
    public val maxHeight: Int? = null,
    /** The same on a network that costs money. */
    public val maxHeightOnMetered: Int? = null,
    /** No quality with more bits per second, unless there is no smaller one. Null for no limit. */
    public val maxBitrate: Long? = null,
    /** Whether HDR may be chosen. Nothing else is chosen on a screen that cannot show it. */
    public val allowsHdr: Boolean = true,
    /** How far from the end of a live stream to be. Null for what the stream wants. */
    public val liveDistance: Duration? = null,
    liveReplay: Duration = 25.seconds,
    /** Decodes on the processor where it can. For finding out whether a decoder of the device is at fault. */
    public val prefersSoftware: Boolean = false,
    /** Whether a queue goes on after an item that cannot be played. A lost connection never skips an item. */
    public val skipsFailedItems: Boolean = false,
    /**
     * Whether a TV may change how often it refreshes for something longer than ten minutes, so that 24 pictures a second
     * do not stutter on 60 Hz. Most TVs go dark for a moment then. So they do it only if the viewer has allowed that in
     * the settings of the device, and not before Android 12.
     */
    public val matchesFrameRate: Boolean = true,
) : Parcelable {
    /** The best one first, such as `listOf("de", "en")`. Empty for the languages of the device. */
    public val audioLanguages: List<String> = audioLanguages.frozen()

    /**
     * How much of a live stream can be replayed without loading it again, from 5 to 120 s. Out of range becomes the
     * nearest one.
     */
    public val liveReplay: Duration = liveReplay.coerceIn(5.seconds, 120.seconds)

    /** The same with some things changed. */
    public fun copy(
        audioLanguages: List<String> = this.audioLanguages,
        subtitles: SubtitlePreference = this.subtitles,
        prefersAudioDescription: Boolean = this.prefersAudioDescription,
        maxHeight: Int? = this.maxHeight,
        maxHeightOnMetered: Int? = this.maxHeightOnMetered,
        maxBitrate: Long? = this.maxBitrate,
        allowsHdr: Boolean = this.allowsHdr,
        liveDistance: Duration? = this.liveDistance,
        liveReplay: Duration = this.liveReplay,
        prefersSoftware: Boolean = this.prefersSoftware,
        skipsFailedItems: Boolean = this.skipsFailedItems,
        matchesFrameRate: Boolean = this.matchesFrameRate,
    ): PlaybackPreferences =
        PlaybackPreferences(
            audioLanguages = audioLanguages,
            subtitles = subtitles,
            prefersAudioDescription = prefersAudioDescription,
            maxHeight = maxHeight,
            maxHeightOnMetered = maxHeightOnMetered,
            maxBitrate = maxBitrate,
            allowsHdr = allowsHdr,
            liveDistance = liveDistance,
            liveReplay = liveReplay,
            prefersSoftware = prefersSoftware,
            skipsFailedItems = skipsFailedItems,
            matchesFrameRate = matchesFrameRate,
        )

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is PlaybackPreferences &&
                audioLanguages == other.audioLanguages &&
                subtitles == other.subtitles &&
                prefersAudioDescription == other.prefersAudioDescription &&
                maxHeight == other.maxHeight &&
                maxHeightOnMetered == other.maxHeightOnMetered &&
                maxBitrate == other.maxBitrate &&
                allowsHdr == other.allowsHdr &&
                liveDistance == other.liveDistance &&
                liveReplay == other.liveReplay &&
                prefersSoftware == other.prefersSoftware &&
                skipsFailedItems == other.skipsFailedItems &&
                matchesFrameRate == other.matchesFrameRate

    override fun hashCode(): Int =
        Objects.hash(
            audioLanguages,
            subtitles,
            prefersAudioDescription,
            maxHeight,
            maxHeightOnMetered,
            maxBitrate,
            allowsHdr,
            liveDistance,
            liveReplay,
            prefersSoftware,
            skipsFailedItems,
            matchesFrameRate,
        )

    override fun toString(): String =
        "PlaybackPreferences(audioLanguages=$audioLanguages, subtitles=$subtitles, " +
            "prefersAudioDescription=$prefersAudioDescription, maxHeight=$maxHeight, " +
            "maxHeightOnMetered=$maxHeightOnMetered, maxBitrate=$maxBitrate, allowsHdr=$allowsHdr, " +
            "liveDistance=$liveDistance, liveReplay=$liveReplay, prefersSoftware=$prefersSoftware, " +
            "skipsFailedItems=$skipsFailedItems, matchesFrameRate=$matchesFrameRate)"

    /** A text to save. [decode] of each later release can read it. It names only what differs from the defaults. */
    public fun encode(): String = toText()

    /** Always 0, because there is no file descriptor in the parcel. */
    override fun describeContents(): Int = 0

    /** Writes the text of [encode] into [dest]. */
    override fun writeToParcel(dest: Parcel, flags: Int): Unit = dest.writeString(encode())

    public companion object {

        /** What [encode] has written, without what this release does not know. Null for null and for any other [text]. */
        public fun decode(text: String?): PlaybackPreferences? = text?.let(::preferencesOf)

        @JvmField
        internal val CREATOR: Parcelable.Creator<PlaybackPreferences> = creator {
            checkNotNull(decode(readString()))
        }
    }
}

/** Which subtitles appear when nobody chooses. The list is complete, so a `when` needs no `else`. */
@Immutable
public sealed interface SubtitlePreference {

    /**
     * What the caption settings of the device say. If captions are on there, it shows them, and first those that also
     * say what can be heard. If not, it shows forced ones, and the language of the viewer when the sound is in none of
     * their languages.
     */
    public data object System : SubtitlePreference

    /** Only what everybody should read, such as the words of an alien. */
    public data object ForcedOnly : SubtitlePreference

    /** The first of these languages that there is. */
    @Immutable
    public class Always(
        languages: List<String> = emptyList(),
        /** Whether those come first that also say what can be heard. */
        public val prefersCaptions: Boolean = false,
    ) : SubtitlePreference {

        /** The best one first. Empty for the languages of the device. */
        public val languages: List<String> = languages.frozen()

        override fun equals(other: Any?): Boolean =
            other is Always && languages == other.languages && prefersCaptions == other.prefersCaptions

        override fun hashCode(): Int = Objects.hash(languages, prefersCaptions)

        override fun toString(): String = "Always(languages=$languages, prefersCaptions=$prefersCaptions)"
    }
}
