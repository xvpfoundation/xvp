package com.xvpfoundation.xvp

import android.content.res.AssetFileDescriptor
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Something that is open or comes next, and what is loaded for it. Rust decides what to load, and what to do if that
 * fails.
 *
 * @property isOnline whether the device has any network at all
 * @property onWait runs when [waits] has changed
 */
internal class Item(
    @Volatile var media: Media,
    @Volatile var opening: Opening,
    private val loader: MediaLoader,
    private val files: LocalFiles,
    private val player: NativePlayer,
    private val isOnline: StateFlow<Boolean>,
    private val onWait: () -> Unit,
    parent: CoroutineScope,
) : AutoCloseable {

    val id: Int = opening.item

    /** What Rust calls it. The app can have given it [another address][media] since. */
    private val address = opening.address

    val isLocal: Boolean = LocalFiles.isLocal(address)

    val trouble = Trouble(isLocal)

    /** The same for each of the [Opening.scripts], by its address. */
    private val troubles = ConcurrentHashMap<String, Trouble>()

    private val downloaded = AtomicLong()

    /** So many bytes came from the [MediaLoader]. What is on this device does not count. */
    val received: Long
        get() = downloaded.get()

    /** Whether everything is known that Rust has to know. A file has to be opened first. */
    var isResolved = !isLocal
        private set

    /** Why it cannot be opened. */
    var failure: XvpException? = null
        private set

    private var file: AssetFileDescriptor? = null

    /**
     * Whether a load waits for a network instead of failing. Nobody should look at an endless spinner, so this is only
     * for what has played already, and for what comes next.
     */
    val isPatient = MutableStateFlow(true)

    /** Whether there is a load that waits for a network. */
    val waits: Boolean
        get() = waiting.get() > 0

    private val waiting = AtomicInteger()
    private val sources = SharedSources()
    private val job = SupervisorJob(parent.coroutineContext.job)

    /** For all that ends with the item. */
    val scope = CoroutineScope(parent.coroutineContext + job)
    private val loads = ConcurrentHashMap<Int, Job>()

    /** What the app itself has named may be anywhere on this device. */
    private val named =
        ConcurrentHashMap.newKeySet<String>().apply { addAll(opening.backups + opening.scripts.map { it.address } + address) }

    init {
        // After the last load nobody reads them any more.
        val _ = job.invokeOnCompletion {
            sources.close()
            synchronized(this) { file?.close() }
        }
    }

    /** Takes over a file that Rust can read without us. Null if there is only something that has to be loaded. */
    fun resolve(file: AssetFileDescriptor?) {
        isResolved = true
        synchronized(this) { if (job.isActive) this.file = file else file?.close() }
    }

    fun resolve(failure: XvpException) {
        isResolved = true
        this.failure = failure
    }

    /** One more file with subtitles, see [Command.AddSubtitles]. */
    fun add(script: Opening.Script) {
        named += script.address
        opening = opening.copy(scripts = opening.scripts + script)
    }

    /** Why nobody can read one of the files. */
    fun explain(news: News.Useless): XvpException =
        troubleOf(opening.scripts.getOrNull(news.script)?.address.orEmpty()).explain(news.problem)

    private fun troubleOf(address: String): Trouble =
        if (opening.scripts.none { it.address == address }) trouble
        else troubles.getOrPut(address) { Trouble(LocalFiles.isLocal(address)) }

    /** What Rust has to know. It closes the file, so each message has one of its own. */
    fun message(): Opening {
        val file = file ?: return opening
        val descriptor = file.parcelFileDescriptor.dup().detachFd()
        return opening.copy(file = MediaFile(descriptor, file.startOffset, file.length))
    }

    fun load(fetch: News.Fetch) {
        val load = scope.launch(WebLoader.DISPATCHER + sources) { answer(fetch) }
        loads[fetch.id] = load
        val _ = load.invokeOnCompletion { loads.remove(fetch.id, load) }
    }

    fun cancel(id: Int) {
        loads[id]?.cancel()
    }

    /** Ends all loads. */
    override fun close() {
        job.cancel()
    }

    private suspend fun answer(fetch: News.Fetch) {
        val request = request(fetch)
        while (true) {
            val sink = RustSink(fetch.id, request)
            val cause = attempt(request, sink)
            if (cause == null) return player.send(Command.Finished(id, fetch.id))
            val isTunnel = cause != Command.Cause.Refused && !isOnline.value && !request.isForThisDevice
            // What Rust has heard already cannot be said again.
            if (!isTunnel || !isPatient.value || sink.hasAnswered) {
                return player.send(Command.Broke(id, fetch.id, cause))
            }
            awaitNetwork()
        }
    }

    /** Loads it, or says why that did not work. */
    private suspend fun attempt(request: MediaRequest, sink: RustSink): Command.Cause? =
        try {
            load(request, sink)
            check(sink.hasAnswered) { "MediaLoader.load has returned without a call of MediaSink.respond" }
            null
        } catch (error: Exception) {
            // Whatever a loader throws after it was cancelled means nothing.
            currentCoroutineContext().ensureActive()
            troubleOf(request.uri).thrown(error)
        }

    private suspend fun load(request: MediaRequest, sink: MediaSink) {
        val isLocal = LocalFiles.isLocal(request.uri)
        if (isLocal && request.uri !in named && !files.mayName(request.uri, address)) {
            throw XvpException.Blocked(AccessProblem.Permission)
        }
        val script = opening.scripts.find { request.purpose == RequestPurpose.Subtitles && it.address == request.uri }
        when {
            script != null -> {
                val file =
                    loader.loadText(request, files, MOST_SUBTITLES)
                        ?: throw XvpException.Damaged("These are no subtitles, or far too many")
                sink.respond(file.status, file.headers - "Content-Length", file.uri)
                sink.write(ByteBuffer.wrap(unicode(file.bytes, script.language)))
            }
            isLocal -> files.load(request, sink)
            else -> loader.load(request, sink)
        }
    }

    private fun request(fetch: News.Fetch): MediaRequest {
        val media = media
        val uri = if (fetch.address == address) LocalFiles.addressOf(media.uri) else fetch.address
        val server = Server.of(uri)
        // Rust can still know parts at the old address after the app has given another one.
        val isOurs = listOf(media.uri, address).any { Server.of(it)?.trusts(server) == true }
        return MediaRequest(
            uri = uri,
            purpose = fetch.reason.purpose,
            headers = if (isOurs && !fetch.isAnonymous) media.headers + fetch.headers else fetch.headers,
            range = fetch.range,
            isHeadOnly = fetch.isHeadOnly,
            skipsCache = fetch.skipsCache,
            isAnonymous = fetch.isAnonymous,
            timeout = fetch.patience ?: PATIENCE,
            mediaId = media.id,
        )
    }

    private suspend fun awaitNetwork() {
        if (waiting.incrementAndGet() == 1) onWait()
        try {
            val _ = combine(isOnline, isPatient) { isOnline, isPatient -> isOnline || !isPatient }.first { it }
        } finally {
            if (waiting.decrementAndGet() == 0) onWait()
        }
    }

    /** Hands an answer over to Rust. */
    @OptIn(InternalXvpApi::class)
    private inner class RustSink(private val load: Int, private val request: MediaRequest) : EagerSink {

        var hasAnswered = false
            private set

        private val isLocal = LocalFiles.isLocal(request.uri)

        override suspend fun respond(status: Int, headers: Map<String, String>, uri: String?) {
            check(!hasAnswered) { "A MediaLoader has called MediaSink.respond twice" }
            hasAnswered = true
            if (status >= 400) troubleOf(request.uri).answered(status, request.purpose)
            player.send(Command.Responded(id, load, reply(status, headers, uri ?: request.uri)))
        }

        override suspend fun write(bytes: ByteBuffer) {
            check(hasAnswered) { "A MediaLoader has called MediaSink.write before MediaSink.respond" }
            if (!bytes.hasRemaining()) return
            if (!isLocal) downloaded.addAndGet(bytes.remaining().toLong())
            // Rust lets the thread wait while it has enough, so this must not be one of the app.
            val isWanted = withContext(WebLoader.DISPATCHER) { player.received(id, load, bytes) }
            if (!isWanted) throw CancellationException("The player is closed")
            bytes.skip()
        }

        override fun offer(bytes: ByteBuffer): Boolean {
            val size = bytes.remaining().toLong()
            return player.offered(id, load, bytes).also { if (it) downloaded.addAndGet(size) }
        }
    }
}

/** How long a server of a stream may be silent. Rust says that only if there is another one, and for films. */
private val PATIENCE = 15.seconds

/**
 * Rust reads half of this as UTF-8, and an older file can have two bytes for each letter. A viewer who picks a film by
 * mistake does not wait for all of it, and it does not fill the memory.
 */
private const val MOST_SUBTITLES = 4 shl 20

internal val News.Fetch.Reason.purpose: RequestPurpose
    get() =
        when (this) {
            News.Fetch.Reason.Manifest -> RequestPurpose.Manifest
            News.Fetch.Reason.Media -> RequestPurpose.Media
            News.Fetch.Reason.Key -> RequestPurpose.Key
            News.Fetch.Reason.Text -> RequestPurpose.Subtitles
            News.Fetch.Reason.Preview -> RequestPurpose.Thumbnail
            News.Fetch.Reason.Service -> RequestPurpose.Service
        }

/** Whether a server on this device itself has the answer. That one needs no network. */
private val MediaRequest.isForThisDevice: Boolean
    get() {
        val host = Server.of(uri)?.host ?: return true
        return host == "localhost" || host == "::1" || host.startsWith("127.")
    }
