@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import android.app.Activity
import android.app.Application
import android.content.Context
import android.os.Bundle
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.MediaRequest
import com.xvpfoundation.xvp.MediaSink
import com.xvpfoundation.xvp.XvpVideoView
import java.io.FileNotFoundException
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.CopyOnWriteArrayList
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec
import kotlin.math.roundToLong

/** An app with downloads. The server is a part of it. */
class FilmApp : Application(), DownloadsHost {
    internal val server by lazy { AssetServer(this) }
    override val downloads: Downloads by lazy { Downloads(this, server) }
}

class FilmActivity : Activity() {
    lateinit var video: XvpVideoView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        video = XvpVideoView(this)
        setContentView(video)
    }
}

/** Gives out the test clips below [ADDRESS], and one of the streams also with AES-128 and as Smooth Streaming. */
internal class AssetServer(private val context: Context) : MediaLoader {
    val requests = CopyOnWriteArrayList<MediaRequest>()

    /** Runs before each answer. */
    @Volatile var onRequest: suspend (MediaRequest) -> Unit = {}

    private val made by lazy { lock() + smooth() }

    fun bytes(name: String): ByteArray? =
        made[name]
            ?: try {
                context.assets.open(name).use { it.readBytes() }
            } catch (_: FileNotFoundException) {
                null
            }

    override suspend fun load(request: MediaRequest, sink: MediaSink) {
        requests += request
        onRequest(request)
        val bytes = bytes(pathOf(request.uri).removePrefix(ADDRESS)) ?: return sink.respond(404)
        val part = request.range?.let { it.first.toInt()..minOf(it.last, bytes.size - 1L).toInt() } ?: bytes.indices
        val headers = mapOf("Content-Length" to "${part.count()}", "ETag" to "\"${bytes.contentHashCode()}\"")
        if (request.range == null) sink.respond(200, headers)
        else sink.respond(206, headers + ("Content-Range" to "bytes ${part.first}-${part.last}/${bytes.size}"))
        if (!request.isHeadOnly) sink.write(ByteBuffer.wrap(bytes, part.first, part.count()))
    }

    /** The low quality without its sound, with a file for each segment as a packager writes them. */
    private fun lock(): Map<String, ByteArray> {
        val film = context.assets.open("stream/low.mp4").use { it.readBytes() }
        val list = context.assets.open("stream/low.m3u8").bufferedReader().use { it.readText() }
        val key = ByteArray(16) { (it * 7).toByte() }
        val files = hashMapOf("locked/key" to key)
        val (length, start) = checkNotNull(Regex("""BYTERANGE="(\d+)@(\d+)"""").find(list)).destructured
        files["locked/init.mp4"] = film.copyOfRange(start.toInt(), start.toInt() + length.toInt())
        val playlist = StringBuilder("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n")
        playlist.append("#EXT-X-MAP:URI=\"init.mp4\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n")
        for ((index, range) in Regex("""BYTERANGE:(\d+)@(\d+)""").findAll(list).withIndex()) {
            val (size, first) = range.destructured
            val cipher = Cipher.getInstance("AES/CBC/PKCS5Padding")
            // Without another word, the number of the segment is the first block.
            val number = ByteArray(16).also { it[15] = index.toByte() }
            cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"), IvParameterSpec(number))
            files["locked/$index.m4s"] = cipher.doFinal(film, first.toInt(), size.toInt())
            playlist.append("#EXTINF:2.0,\n$index.m4s\n")
        }
        files["locked/film.m3u8"] = playlist.append("#EXT-X-ENDLIST\n").toString().encodeToByteArray()
        files["live.m3u8"] =
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXTINF:2.0,\n1.ts\n".encodeToByteArray()
        files["licence.m3u8"] =
            """
            #EXTM3U
            #EXT-X-VERSION:7
            #EXT-X-TARGETDURATION:2
            #EXT-X-PLAYLIST-TYPE:VOD
            #EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://a",KEYFORMAT="com.apple.streamingkeydelivery"
            #EXTINF:2.0,
            1.m4s
            #EXT-X-ENDLIST
            """
                .trimIndent()
                .encodeToByteArray()
        return files
    }

    /** One picture and two sounds. The server cuts out the fragments, and no file has the setup of the decoders. */
    private fun smooth(): Map<String, ByteArray> {
        val files = HashMap<String, ByteArray>()
        val manifest = StringBuilder("<SmoothStreamingMedia MajorVersion=\"2\" MinorVersion=\"0\" Duration=\"120000000\">")
        fun add(name: String, scale: Int, stream: String, level: (setup: ByteArray) -> String) {
            val film = context.assets.open("stream/$name.mp4").use { it.readBytes() }
            val list = context.assets.open("stream/$name.m3u8").bufferedReader().use { it.readText() }
            val segments = Regex("""#EXTINF:([\d.]+),\s+#EXT-X-BYTERANGE:(\d+)@(\d+)""").findAll(list).toList()
            manifest.append("<StreamIndex $stream TimeScale=\"$scale\" Url=\"$name({bitrate})/{start time}\">")
            manifest.append("<QualityLevel Bitrate=\"40000\" ${level(film)}/>")
            var start = 0L
            for (segment in segments) {
                val (seconds, size, first) = segment.destructured
                val length = (seconds.toDouble() * scale).roundToLong()
                manifest.append("<c t=\"$start\" d=\"$length\"/>")
                files["film.ism/$name(40000)/$start"] = film.copyOfRange(first.toInt(), first.toInt() + size.toInt())
                start += length
            }
            manifest.append("</StreamIndex>")
        }
        add("low", scale = 12_288, "Type=\"video\"") { film ->
            // The box has the length of both parameter sets in front of them, and here they follow a start code.
            val box = ByteBuffer.wrap(film).apply { position(String(film, Charsets.ISO_8859_1).indexOf("avcC") + 9) }
            val sets = List(2) {
                val _ = box.get() // how many there are
                ByteArray(box.getShort().toInt()).also { set -> box.get(set) }.toHexString()
            }
            "FourCC=\"H264\" MaxWidth=\"160\" MaxHeight=\"90\" CodecPrivateData=\"${sets.joinToString("") { "00000001$it" }}\""
        }
        for ((name, language) in mapOf("english" to "en", "german" to "de")) {
            add(name, scale = 48_000, "Type=\"audio\" Language=\"$language\"") {
                "FourCC=\"AACL\" SamplingRate=\"48000\" Channels=\"1\""
            }
        }
        files["film.ism/Manifest"] = manifest.append("</SmoothStreamingMedia>").toString().encodeToByteArray()
        return files
    }

    companion object {
        const val ADDRESS = "https://films.test/"
    }
}

/** For a device in a plane. */
internal object NoServer : MediaLoader {
    override suspend fun load(request: MediaRequest, sink: MediaSink): Unit =
        throw IOException("Nobody should ask for ${request.uri.substringAfterLast('/')}")
}
