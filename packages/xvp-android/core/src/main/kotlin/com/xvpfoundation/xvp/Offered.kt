package com.xvpfoundation.xvp

/** What an item has to choose from: tracks for the app, and their places in the [News.Offer] for Rust. */
internal class Offered(
    video: List<Track.Video> = emptyList(),
    /** The place of each one of [video] in the offer. */
    private val pictures: List<Int> = video.indices.toList(),
    audio: List<Track.Audio> = emptyList(),
    subtitles: List<Track.Subtitles> = emptyList(),
    /** So many of the first [subtitles] are in the media. The others are files of their own. */
    private val inside: Int = subtitles.size,
    unsupported: List<Track> = emptyList(),
    /** Places of text tracks in films that can also be the second language. */
    private val second: Set<Int> = emptySet(),
) {
    // Frozen here, so that all states of the player share the same lists.

    /** The best one first. */
    val video: List<Track.Video> = video.frozen()

    /** In the order of the offer, like the [subtitles]. */
    val audio: List<Track.Audio> = audio.frozen()

    val subtitles: List<Track.Subtitles> = subtitles.frozen()

    /** Pictures and sound that nothing on this device decodes. Rust has no place for them. */
    val unsupported: List<Track> = unsupported.frozen()

    fun video(place: Int): Track.Video? = video.getOrNull(pictures.indexOf(place))

    fun audio(place: Int): Track.Audio? = audio.getOrNull(place)

    fun subtitles(place: Int?): Track.Subtitles? = place?.let(subtitles::getOrNull)

    /** The place of a track in the offer. Null if the item does not have it. */
    fun place(track: Track): Int? =
        when (track) {
            is Track.Video -> pictures.getOrNull(video.indexOfFirst { it.id == track.id })
            is Track.Audio -> audio.indexOfFirst { it.id == track.id }.takeIf { it >= 0 }
            is Track.Subtitles -> subtitles.indexOfFirst { it.id == track.id }.takeIf { it >= 0 }
        }

    /** The track with the same ID. */
    fun same(track: Track.Video): Track.Video? = video.find { it.id == track.id }

    fun same(track: Track.Audio): Track.Audio? = audio.find { it.id == track.id }

    fun same(track: Track.Subtitles): Track.Subtitles? = subtitles.find { it.id == track.id }

    /** The track of a file, by its place in [Media.subtitles]. Null if the offer is older than the file. */
    fun file(place: Int): Track.Subtitles? = subtitles.getOrNull(inside + place)

    fun canBeSecond(track: Track.Subtitles): Boolean = place(track)?.let { it >= inside || it in second } == true
}

/** Makes tracks for the app. Their IDs come from what they are, so that they are the same after a new connection. */
internal fun News.Offer.tracks(): Offered {
    val names = Names()
    val video = pictures.map { it.video(names) }
    val best =
        video.indices.sortedWith(
            compareByDescending<Int> { video[it].size?.run { width.toLong() * height } ?: 0L }
                .thenByDescending { video[it].bitrate ?: 0L }
        )
    return Offered(
        video = best.map(video::get),
        pictures = best,
        audio = sounds.map { it.audio(names) },
        subtitles =
            subtitles.map { subtitle ->
                Track.Subtitles(
                    id =
                        names.of(
                            "subtitles",
                            subtitle.service,
                            subtitle.language,
                            "forced".takeIf { subtitle.isForced },
                            "captions".takeIf { subtitle.isCaptions },
                            "generated".takeIf { subtitle.isMachineGenerated },
                            "translation".takeIf { subtitle.isTranslation },
                            subtitle.label,
                        ),
                    label = subtitle.label,
                    mimeType = SUBTITLE_TYPES[subtitle.codec],
                    language = subtitle.language,
                    isForced = subtitle.isForced,
                    isCaptions = subtitle.isCaptions,
                    isMachineGenerated = subtitle.isMachineGenerated,
                    isTranslation = subtitle.isTranslation,
                )
            },
        // Rust puts the files behind all others, and says nothing of their format.
        inside = subtitles.count { it.codec.isNotEmpty() },
        second =
            subtitles.indices.filterTo(mutableSetOf()) {
                val track = subtitles[it]
                if (twoSubtitles) track.codec in TEXT_CODECS
                else track.service != null && (track.codec == "cea608" || track.codec == "cea708")
            },
        unsupported = missing.map { if (it.isPicture) it.video(names) else it.audio(names) },
    )
}

/** Even where Rust has no name for the codec, it says "video/mp4". */
private val Quality.isPicture: Boolean
    get() = mimeType?.startsWith("video/") == true

private fun Quality.video(names: Names): Track.Video {
    val type = androidType(mimeType, Lane.Picture)
    val size = size?.let { (width, height) -> VideoSize(width, height) }
    val lines = size?.run { "${width}x$height" }
    val label = label.takeIf { it != lines }
    return Track.Video(
        id = names.of("video", lines, type, bitrate, range, label),
        label = label,
        mimeType = type,
        size = size,
        frameRate = frameRate?.toFloat(),
        bitrate = bitrate.takeIf { it > 0 },
        dynamicRange =
            when {
                type == "video/dolby-vision" -> DynamicRange.DolbyVision
                range == Quality.Range.Pq -> DynamicRange.Hdr10
                range == Quality.Range.Hlg -> DynamicRange.Hlg
                else -> DynamicRange.Sdr
            },
    )
}

private fun Quality.audio(names: Names): Track.Audio {
    val type = androidType(mimeType, Lane.Sound)
    return Track.Audio(
        id =
            names.of(
                "audio",
                language,
                type,
                channels,
                bitrate,
                "description".takeIf { isDescription },
                "generated".takeIf { isMachineGenerated },
                "translation".takeIf { isTranslation },
                label,
            ),
        label = label,
        mimeType = type,
        language = language,
        channels = channels,
        bitrate = bitrate.takeIf { it > 0 },
        isDescription = isDescription,
        isMachineGenerated = isMachineGenerated,
        isTranslation = isTranslation,
    )
}

/** Makes IDs. If two tracks say the same about themselves, a number tells them apart. */
private class Names {
    private val counts = HashMap<String, Int>()

    fun of(vararg parts: Any?): String {
        // Without a slash, so that a log can show them, see `printed`.
        val name = parts.filterNotNull().joinToString("-").replace('/', '.')
        val count = counts.merge(name, 1, Int::plus)
        return if (count == 1) name else "$name-$count"
    }
}

/**
 * The name that Android has for the codec in a MIME type such as `video/mp4; codecs="avc1.64001f,mp4a.40.2"`. Null if it
 * has none, or if the media says only what the container is.
 */
internal fun androidType(mimeType: String?, lane: Lane): String? {
    val type = mimeType?.substringBefore(';')?.trim()?.lowercase() ?: return null
    val names = if (lane == Lane.Picture) PICTURE_TYPES else SOUND_TYPES
    // A name can have a profile behind it, and a stream names pictures and sound together.
    val codecs = mimeType.substringAfter("codecs=", "").trim('"', ' ').split(',').map { it.trim().lowercase() }
    val known = codecs.firstNotNullOfOrNull { codec -> names[codec] ?: names[codec.substringBefore('.')] }
    return known ?: type.takeIf { it in names.values }
}

/** As RFC 6381 names them, or FFmpeg if that does not. */
private val PICTURE_TYPES =
    mapOf(
        "avc1" to "video/avc",
        "avc3" to "video/avc",
        "h264" to "video/avc",
        "hvc1" to "video/hevc",
        "hev1" to "video/hevc",
        "hevc" to "video/hevc",
        "dvh1" to "video/dolby-vision",
        "dvhe" to "video/dolby-vision",
        "dva1" to "video/dolby-vision",
        "dvav" to "video/dolby-vision",
        "dav1" to "video/dolby-vision",
        "av01" to "video/av01",
        "av1" to "video/av01",
        "vp09" to "video/x-vnd.on2.vp9",
        "vp9" to "video/x-vnd.on2.vp9",
        "vp08" to "video/x-vnd.on2.vp8",
        "vp8" to "video/x-vnd.on2.vp8",
        "mp4v" to "video/mp4v-es",
        "mpeg4" to "video/mp4v-es",
        "mpeg2video" to "video/mpeg2",
        "h263" to "video/3gpp",
    )

private val SOUND_TYPES =
    mapOf(
        "mp4a.69" to "audio/mpeg",
        "mp4a.6b" to "audio/mpeg",
        "mp3" to "audio/mpeg",
        "mp2" to "audio/mpeg-l2",
        "mp1" to "audio/mpeg-l1",
        "mp4a" to "audio/mp4a-latm",
        "aac" to "audio/mp4a-latm",
        "ac-3" to "audio/ac3",
        "ac3" to "audio/ac3",
        "ec-3" to "audio/eac3",
        "eac3" to "audio/eac3",
        "ac-4" to "audio/ac4",
        "ac4" to "audio/ac4",
        "dtsc" to "audio/vnd.dts",
        "dts" to "audio/vnd.dts",
        "mlpa" to "audio/true-hd",
        "truehd" to "audio/true-hd",
        "opus" to "audio/opus",
        "vorbis" to "audio/vorbis",
        "flac" to "audio/flac",
        "alac" to "audio/alac",
        "samr" to "audio/3gpp",
        "amr_nb" to "audio/3gpp",
        "sawb" to "audio/amr-wb",
        "amr_wb" to "audio/amr-wb",
        // Android has no names for these two. Others call them this.
        "wavpack" to "audio/x-wavpack",
        "tta" to "audio/x-tta",
    )

/** By the names that Rust has for them. */
private val TEXT_CODECS =
    setOf("webvtt", "subrip", "ass", "ssa", "mov_text", "text", "dvb_teletext", "eia_608", "cea608", "cea708")

private val SUBTITLE_TYPES =
    mapOf(
        "webvtt" to "text/vtt",
        "wvtt" to "text/vtt",
        "subrip" to "application/x-subrip",
        "ass" to "text/x-ssa",
        "ssa" to "text/x-ssa",
        "ttml" to "application/ttml+xml",
        "stpp" to "application/ttml+xml",
        "mov_text" to "application/x-quicktime-tx3g",
        "dvb_teletext" to "application/teletext",
        "eia_608" to "application/cea-608",
        "cea608" to "application/cea-608",
        "cea708" to "application/cea-708",
    )
