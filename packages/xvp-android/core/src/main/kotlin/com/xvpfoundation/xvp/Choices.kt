package com.xvpfoundation.xvp

import kotlin.time.Duration

/**
 * Which tracks of an item are on, and what the viewer has chosen for this item alone. After a failure the item opens
 * again, and then what they have chosen [before] still counts.
 */
internal class Choices(before: Choices? = null) {

    var offered = Offered()
        private set

    /** The quality to show. Null for the best one that the network carries. */
    var video: Track.Video? = before?.video

    /** The sound to play. Null for what the preferences say. */
    var audio: Track.Audio? = before?.audio
        set(value) {
            field = value
            isAudioOnItsWay = value != null
        }

    /** The subtitles to show. Null for what the preferences say. */
    var subtitles: Track.Subtitles? = before?.subtitles
        set(value) {
            field = value
            isTextOnItsWay = value != null
        }

    /** Whether the viewer has just switched subtitles off. Then only forced ones can be on. */
    var hidesSubtitles: Boolean = before?.hidesSubtitles == true

    var second: Track.Subtitles? = before?.second

    /** The place in [Media.subtitles] of a file to show as soon as it is [offered]. */
    var awaited: Int? = before?.awaited

    var subtitleDelay: Duration = before?.subtitleDelay ?: Duration.ZERO

    var repeatedRange: ClosedRange<Duration>? = before?.repeatedRange

    // What Rust plays and shows, as it has said last.
    private var picture: Track.Video? = null
    private var sound: Track.Audio? = null
    private var text: Track.Subtitles? = null

    // Rust still talks about the track from before until it has heard of a choice.
    private var isAudioOnItsWay = audio != null
    private var isTextOnItsWay = subtitles != null

    /** The sound that something here decodes. */
    private var audible = emptyList<Track.Audio>()

    /** What nothing here decodes: what the offer names, and sound for which every decoder has given up since. */
    private var unsupported = emptyList<Track>()

    /** The last answer of [tracks]. */
    private var tracks = Tracks()

    /** There is another list, because the item has opened or has a new connection. */
    fun offer(offered: Offered) {
        this.offered = offered
        picture = picture?.let(offered::same)
        sound = sound?.let(offered::same)
        text = text?.let(offered::same)
        second = second?.let(offered::same)?.takeIf(offered::canBeSecond)
        audible = offered.audio
        unsupported = offered.unsupported
    }

    fun hear(news: News.Chosen) {
        if (news.lane == Lane.Picture) {
            picture = offered.video(news.choice)
        } else {
            sound = offered.audio(news.choice)
            if (sound?.id == audio?.id) isAudioOnItsWay = false
        }
    }

    fun hear(news: News.SubtitlesOn) {
        text = offered.subtitles(news.choice)
        if (text?.id == subtitles?.id) isTextOnItsWay = false
        if (currentSubtitles?.id == second?.id) second = null
    }

    /** Nobody can read a file, and Rust shows the next best in its place. */
    fun hear(news: News.Useless) {
        val track = offered.file(news.script) ?: return
        if (subtitles?.id == track.id) subtitles = null
        if (second?.id == track.id) second = null
    }

    /** Nothing decodes the sound that is on now. */
    fun hearMute() {
        val track = currentAudio ?: return
        unsupported = (unsupported + track).frozen()
        audible = (audible - track).frozen()
    }

    private val currentAudio: Track.Audio?
        get() = (audio?.takeIf { isAudioOnItsWay }?.let(offered::same) ?: sound).takeIf { it in audible }

    val currentSubtitles: Track.Subtitles?
        get() =
            subtitles?.takeIf { isTextOnItsWay }?.let(offered::same)
                ?: text?.takeIf { !hidesSubtitles || it.isForced }

    val hasVideo: Boolean
        get() = offered.video.isNotEmpty()

    /** All of it for the app. It is the same object as long as nothing is different. */
    fun tracks(): Tracks {
        val new =
            Tracks(
                video = offered.video,
                audio = audible,
                subtitles = offered.subtitles,
                currentVideo = picture,
                selectedVideo = video,
                currentAudio = currentAudio,
                currentSubtitles = currentSubtitles,
                secondSubtitles = second,
                unsupported = unsupported,
            )
        if (new != tracks) tracks = new
        return tracks
    }

    /** All that the viewer has chosen, for an engine that has just opened the item, or has just said what there is. */
    fun commands(): List<Command> = buildList {
        video?.let(offered::place)?.let { add(Command.Select(Lane.Picture, it)) }
        audio?.let(offered::place)?.let { add(Command.Select(Lane.Sound, it)) }
        if (subtitles != null || second != null || subtitleDelay != Duration.ZERO) add(showSubtitles())
        repeatedRange?.let { add(Command.SetRepeatedRange(it)) }
    }

    /** What the preferences say counts for the engine, too. So it needs to hear only of a choice, and not of none. */
    fun showSubtitles(): Command.ShowSubtitles =
        Command.ShowSubtitles(
            choice = subtitles?.let(offered::place)?.let(SubtitleChoice::Track) ?: SubtitleChoice.Automatic,
            second = second?.let(offered::place),
            delay = subtitleDelay,
        )
}

/** What a viewer likes who chooses this [track]. */
internal fun PlaybackPreferences.liking(track: Track.Audio): PlaybackPreferences =
    copy(
        audioLanguages = listOfNotNull(track.language) + audioLanguages.filter { it != track.language },
        prefersAudioDescription = track.isDescription,
    )

/** The same for subtitles, where null switches them off. */
internal fun PlaybackPreferences.liking(track: Track.Subtitles?): PlaybackPreferences {
    if (track == null) return copy(subtitles = SubtitlePreference.ForcedOnly)
    val others = (subtitles as? SubtitlePreference.Always)?.languages.orEmpty().filter { it != track.language }
    return copy(subtitles = SubtitlePreference.Always(listOfNotNull(track.language) + others, track.isCaptions))
}
