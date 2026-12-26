package com.xvpfoundation.xvp

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.runtime.Immutable
import java.io.IOException
import java.net.SocketTimeoutException
import java.util.Objects
import kotlin.time.Duration
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

/** Looks into media without playing it. It holds nothing open, so nobody has to close it. */
public class MediaInspector(
    context: Context,
    /** Where bytes come from. Take that of your player. */
    private val loader: MediaLoader = MediaLoader.System,
) {
    private val context = context.applicationContext
    private val files = LocalFiles(this.context)

    init {
        SystemLoader.start(this.context)
    }

    /**
     * What it is, how long it is and what is in it.
     *
     * @throws XvpException if it cannot be read
     */
    public suspend fun inspect(media: Media): MediaInfo =
        look(media) { found ->
            val problem = found.failure
            // What this device cannot play is not broken.
            val isReadable = problem == null || problem is XvpException.Unsupported || problem is XvpException.Output
            if (!isReadable) throw problem
            val offered = found.offered
            val interpreter = Interpreter()
            MediaInfo(
                duration = found.timeline?.takeIf { !it.isLive }?.let { it.end - it.start },
                isLive = found.timeline?.isLive == true,
                videoSize = offered.video.firstOrNull()?.let { it.size ?: sizeOfPictures() },
                tracks = Tracks(offered.video, offered.audio, offered.subtitles),
                metadata = interpreter.metadata(found.about, found.sessionData),
                chapters = media.chapters.ifEmpty { found.about?.let(interpreter::chapters).orEmpty() },
                problem = problem,
            )
        }

    /**
     * The picture at [position], at most [maxSize] pixels wide and high. Null if there is none.
     *
     * @param position null for the cover of the file, or a picture that shows more than black
     * @throws XvpException if it cannot be read
     */
    public suspend fun thumbnail(media: Media, position: Duration? = null, maxSize: Int = 512): Bitmap? {
        require(maxSize > 0) { "maxSize is $maxSize" }
        return look(media, start = position) { found ->
            val cover = found.cover?.takeIf { position == null }?.let { decodePicture(it.image, maxSize) }
            when {
                cover != null -> cover
                found.failure != null -> throw found.failure
                position != null -> picture(position, maxSize)
                else -> pictureWithLight(found.range(media.clip), maxSize)
            }
        }
    }

    /**
     * Reads a list of channels or a podcast: M3U, PLS, XSPF, ASX, WPL or RSS. Whatever else is there, such as a stream or
     * a film, is one thing to play, so the list has only that. So you can ask for any address that a viewer has typed.
     *
     * @throws XvpException if nothing can be loaded
     */
    public suspend fun playlist(uri: String): List<Media> =
        withContext(Dispatchers.IO) {
            val text = loadText(MediaRequest(LocalFiles.addressOf(uri), RequestPurpose.Manifest))
            Native.failure?.let { throw missingLibrary(it) }
            val entries = text?.let(::entries).orEmpty()
            entries.map { (address, title) -> Media(address, title = title.ifEmpty { null }) }.ifEmpty { listOf(Media(uri)) }
        }

    private fun entries(list: SmallFile): List<Pair<String, String>> {
        val bytes = unicode(list.bytes, language = null)
        val address = list.uri.encodeToByteArray()
        return Native.playlist(bytes, bytes.size, address, address.size)?.let(::decodeList).orEmpty()
    }

    /** Whether this device plays a type such as `video/mp4; codecs="hvc1.2.4.L153.B0"`. */
    public suspend fun canPlay(mimeType: String): Boolean =
        withContext(Dispatchers.IO) {
            if (Native.failure != null) return@withContext false
            Decoders.announce(context)
            val type = mimeType.encodeToByteArray()
            Native.plays(type, type.size)
        }

    /** Opens the media, does something with it, and closes it again in any case. */
    private suspend fun <T> look(media: Media, start: Duration? = null, act: suspend Look.(Look.Found) -> T): T =
        withContext(Dispatchers.IO) {
            turns.withPermit {
                val look = Look(context, loader, files)
                try {
                    look.act(look.open(media, start))
                } finally {
                    withContext(NonCancellable) { look.close() }
                }
            }
        }

    /** Null if something else than a text is there. */
    private suspend fun loadText(request: MediaRequest): SmallFile? {
        val file =
            try {
                loader.loadText(request, files) ?: return null
            } catch (error: Exception) {
                currentCoroutineContext().ensureActive()
                throw when (error) {
                    is XvpException -> error
                    is IOException -> XvpException.Network(isTimeout = error is SocketTimeoutException, error)
                    else -> XvpException.Blocked(AccessProblem.RefusedByApp, error)
                }
            }
        if (file.status < 400) return file
        val answer = reply(file.status, file.headers, file.uri)
        throw XvpException.Http(answer.status, request.purpose, answer.wait)
    }

    private companion object {
        /** For the whole process. A device has few decoders, and the film that somebody watches needs one of them. */
        val turns = Semaphore(2)
    }
}

/** What is in a file or stream. */
@Immutable
public class MediaInfo(
    /** Null for a live stream. */
    public val duration: Duration? = null,
    /** Whether it is a live stream. False if nobody could find that out. */
    public val isLive: Boolean = false,
    /** The size of the best quality. Null for sound alone. */
    public val videoSize: VideoSize? = null,
    /** All that this device can play. Nothing is chosen. */
    public val tracks: Tracks = Tracks(),
    /** What the file says. The picture is not here, because [MediaInspector.thumbnail] has it. */
    public val metadata: Metadata = Metadata(),
    chapters: List<Chapter> = emptyList(),
    /** Why this device would not play it. Null if it does. */
    public val problem: XvpException? = null,
) {
    /** The parts that have a name, in their order. */
    public val chapters: List<Chapter> = chapters.frozen()

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is MediaInfo &&
                duration == other.duration &&
                isLive == other.isLive &&
                videoSize == other.videoSize &&
                tracks == other.tracks &&
                metadata == other.metadata &&
                chapters == other.chapters &&
                problem == other.problem

    override fun hashCode(): Int = Objects.hash(duration, isLive, videoSize, tracks, metadata, chapters, problem)

    override fun toString(): String =
        "MediaInfo(duration=$duration, isLive=$isLive, videoSize=$videoSize, tracks=$tracks, metadata=$metadata, " +
            "chapters=${chapters.size}, problem=$problem)"
}
