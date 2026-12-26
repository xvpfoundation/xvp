package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.Chapter
import com.xvpfoundation.xvp.Cmcd
import com.xvpfoundation.xvp.Marker
import com.xvpfoundation.xvp.MarkerKind
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.SubtitleFile
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.downloads.DownloadStatus.Done
import com.xvpfoundation.xvp.downloads.DownloadStatus.Failed
import com.xvpfoundation.xvp.downloads.DownloadStatus.Paused
import com.xvpfoundation.xvp.downloads.DownloadStatus.Running
import com.xvpfoundation.xvp.downloads.DownloadStatus.Waiting
import kotlin.time.Duration
import kotlin.time.Duration.Companion.nanoseconds
import org.json.JSONArray
import org.json.JSONObject

/** A [Download], and what only we have to know of it. */
internal data class Entry(
    val media: Media,
    /** The address of the media when it was added. What is on the disk answers to it, also after it got another one. */
    val source: String,
    val options: DownloadOptions,
    /** Says which one is older. */
    val number: Long,
    val status: DownloadStatus = Waiting,
    val bytes: Long = 0,
    val total: Long? = null,
    val fraction: Float? = null,
    /** Whether the film or the stream is on the disk. The [status] is also about pictures and subtitles of the app. */
    val isComplete: Boolean = false,
    /** The strong `ETag` that all parts of a film came with. Empty if they did not say the same. Null before the first. */
    val version: String? = null,
    /** The name of its [Folder]. */
    val folder: String = Folder.nameOf(media.id),
) {
    val id: String
        get() = media.id

    fun asDownload() = Download(media, status, bytes, total, fraction)
}

/** For the disk. A [Media] has only a `Parcel`, and Android can change what is in that. */
internal fun Entry.toJson(): JSONObject =
    JSONObject()
        .put("media", media.toJson())
        .put("source", source)
        .put("maxHeight", options.maxHeight)
        .put("audio", JSONArray(options.audioLanguages))
        .put("subtitles", JSONArray(options.subtitleLanguages))
        .put("needsUnmetered", options.needsUnmetered)
        .put("number", number)
        .put(
            "status",
            when (status) {
                Waiting,
                Running -> "waiting" // the process has ended, whenever somebody reads this
                Paused -> "paused"
                Done -> "done"
                is Failed -> "failed"
            },
        )
        .put("bytes", bytes)
        .put("total", total)
        .put("fraction", fraction?.toDouble())
        .put("isComplete", isComplete)
        .put("version", version)

/** @param error why it has failed. Null if nobody knows that any more, and then it tries again */
internal fun Entry(json: JSONObject, folder: String, error: XvpException?): Entry =
    Entry(
        media = Media(json.getJSONObject("media")),
        source = json.getString("source"),
        options =
            DownloadOptions(
                maxHeight = json.maybe("maxHeight", JSONObject::getInt),
                audioLanguages = json.getJSONArray("audio").map(JSONArray::getString),
                subtitleLanguages = json.getJSONArray("subtitles").map(JSONArray::getString),
                needsUnmetered = json.getBoolean("needsUnmetered"),
            ),
        number = json.getLong("number"),
        status =
            when (json.getString("status")) {
                "paused" -> Paused
                "done" -> Done
                "failed" -> error?.let(::Failed) ?: Waiting
                else -> Waiting
            },
        bytes = json.getLong("bytes"),
        total = json.maybe("total", JSONObject::getLong),
        fraction = json.maybe("fraction", JSONObject::getDouble)?.toFloat(),
        // Once the status was all that was written about it.
        isComplete = json.maybe("isComplete", JSONObject::getBoolean) ?: (json.getString("status") == "done"),
        // Nobody knows with which version such a download has begun.
        version = json.text("version") ?: "".takeIf { !json.has("isComplete") },
        folder = folder,
    )

private fun Media.toJson(): JSONObject =
    JSONObject()
        .put("uri", uri)
        .put("id", id)
        .put("title", title)
        .put("artist", artist)
        .put("album", album)
        .put("artwork", artwork)
        .put("start", start?.inWholeNanoseconds)
        .put("clipStart", clip?.start?.inWholeNanoseconds)
        .put("clipEnd", clip?.endInclusive?.inWholeNanoseconds)
        .put("headers", JSONObject(headers))
        .put("backups", JSONArray(backups))
        .put(
            "subtitles",
            subtitles.toJson {
                put("uri", it.uri)
                    .put("language", it.language)
                    .put("label", it.label)
                    .put("isForced", it.isForced)
                    .put("isCaptions", it.isCaptions)
            },
        )
        .put(
            "chapters",
            chapters.toJson {
                put("title", it.title)
                    .put("start", it.start.inWholeNanoseconds)
                    .put("end", it.end?.inWholeNanoseconds)
            },
        )
        .put(
            "markers",
            markers.toJson {
                put("kind", it.kind.toString())
                    .put("start", it.start.inWholeNanoseconds)
                    .put("end", it.end?.inWholeNanoseconds)
            },
        )
        .put(
            "cmcd",
            cmcd?.let {
                JSONObject()
                    .put("contentId", it.contentId)
                    .put("sessionId", it.sessionId)
                    .put("inHeaders", it.inHeaders)
            },
        )
        .put("playsAds", playsAds)
        .put("mimeType", mimeType)

private fun Media(json: JSONObject): Media {
    val clipStart = json.time("clipStart")
    val clipEnd = json.time("clipEnd")
    val headers = json.getJSONObject("headers")
    return Media(
        uri = json.getString("uri"),
        id = json.getString("id"),
        title = json.text("title"),
        artist = json.text("artist"),
        album = json.text("album"),
        artwork = json.text("artwork"),
        start = json.time("start"),
        clip = if (clipStart != null && clipEnd != null) clipStart..clipEnd else null,
        headers = headers.keys().asSequence().associateWith(headers::getString),
        backups = json.getJSONArray("backups").map(JSONArray::getString),
        subtitles =
            json.getJSONArray("subtitles").map(JSONArray::getJSONObject).map {
                SubtitleFile(
                    uri = it.getString("uri"),
                    language = it.text("language"),
                    label = it.text("label"),
                    isForced = it.getBoolean("isForced"),
                    isCaptions = it.getBoolean("isCaptions"),
                )
            },
        chapters =
            json.getJSONArray("chapters").map(JSONArray::getJSONObject).map {
                Chapter(it.getString("title"), it.getLong("start").nanoseconds, it.time("end"))
            },
        markers =
            json.getJSONArray("markers").map(JSONArray::getJSONObject).mapNotNull {
                val name = it.getString("kind")
                val kind = MarkerKinds.find { kind -> kind.toString() == name } ?: return@mapNotNull null
                Marker(kind, it.getLong("start").nanoseconds, it.time("end"))
            },
        cmcd =
            json.maybe("cmcd", JSONObject::getJSONObject)?.let {
                Cmcd(it.getString("contentId"), it.text("sessionId"), it.getBoolean("inHeaders"))
            },
        playsAds = json.getBoolean("playsAds"),
        mimeType = json.text("mimeType"),
    )
}

private val MarkerKinds = listOf(MarkerKind.Intro, MarkerKind.Recap, MarkerKind.Credits)

private fun <T> List<T>.toJson(write: JSONObject.(T) -> Unit) = JSONArray(map { JSONObject().apply { write(it) } })

private fun <T> JSONArray.map(read: JSONArray.(Int) -> T): List<T> = List(length()) { read(it) }

private fun <T : Any> JSONObject.maybe(name: String, read: JSONObject.(String) -> T): T? =
    if (has(name)) read(name) else null

private fun JSONObject.text(name: String): String? = maybe(name, JSONObject::getString)

private fun JSONObject.time(name: String): Duration? =
    maybe(name, JSONObject::getLong)?.let { if (it == Long.MAX_VALUE) Duration.INFINITE else it.nanoseconds }
