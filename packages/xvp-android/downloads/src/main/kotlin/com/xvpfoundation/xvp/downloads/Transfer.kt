@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.DownloadPlan
import com.xvpfoundation.xvp.DownloadPlanner
import com.xvpfoundation.xvp.DownloadProblem
import com.xvpfoundation.xvp.DownloadProgress
import com.xvpfoundation.xvp.DownloadStep
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.RequestPurpose
import com.xvpfoundation.xvp.XvpException
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Loads one download into its folder. Rust says what to do next, and this does it.
 *
 * @param free how many bytes the disk has room for
 * @param onProgress is called a few times in each second
 * @param onVersion is called for each file with what [LoadSink.version] says, before the file is there
 */
internal class Transfer(
    private val entry: Entry,
    private val folder: Folder,
    private val planner: DownloadPlanner,
    private val loader: MediaLoader,
    private val clock: TimeSource,
    private val free: () -> Long,
    private val onProgress: (DownloadProgress) -> Unit,
    private val onVersion: (String?) -> Unit,
) {
    private val start = clock.markNow()
    private val now: Duration
        get() = start.elapsedNow()

    /** Counts what has arrived, so that a server gets more patience if it has only stumbled. */
    private var arrivals = 0

    /** Returns when all of it is there. Whoever cancels this can go on later. */
    suspend fun run() {
        open().use { plan ->
            var tries = 0
            while (true) {
                val before = arrivals
                try {
                    carryOut(plan)
                    break
                } catch (error: XvpException) {
                    if (arrivals > before) tries = 0
                    val pause = PAUSES.getOrNull(tries++)
                    if (pause == null || !error.canPass) throw error
                    delay(pause)
                }
            }
        }
        loadExtras()
    }

    /** Makes the plan, and tells it what is there. */
    private fun open(): DownloadPlan {
        val state = folder.state()
        val plan =
            state?.let(planner::resume)
                ?: planner.begin(
                    entry.media.copy(uri = entry.source),
                    entry.options.maxHeight,
                    entry.options.audioLanguages,
                    entry.options.subtitleLanguages,
                )
        for (file in folder.files.listFiles().orEmpty()) {
            if (file.name != DownloadPlanner.STATE) plan.found(file.name, file.length())
        }
        // The first address is what a player opens. The others are only good for loading, and the state has the last one.
        plan.renew(entry.media.uri)
        return plan
    }

    /** What the app has named for itself. It comes last, and nothing here can fail, because a film is good without it. */
    private suspend fun loadExtras() {
        val extras = entry.extras()
        for (file in folder.extras.listFiles().orEmpty()) {
            if (extras.none { it.name == file.name }) file.delete()
        }
        var missing = extras.filterNot { File(folder.extras, it.name).exists() }
        for (pause in EXTRA_PAUSES) {
            if (missing.isEmpty()) return
            delay(pause)
            missing = missing.filter { load(it).canPass }
        }
    }

    private suspend fun load(extra: Extra): End {
        val purpose = if (extra.uri == entry.media.artwork) RequestPurpose.Artwork else RequestPurpose.Subtitles
        val load = DownloadStep.Load(extra.name, extra.uri, range = null, purpose, isFile = true)
        val end = FileSink(load, File(folder.extras, extra.name)).fill()
        if (end !is End.Stored) logWarning("A picture or subtitles that the app has named did not come")
        return end
    }

    private suspend fun carryOut(plan: DownloadPlan) = coroutineScope {
        val ends = ConcurrentLinkedQueue<Pair<DownloadStep.Load, End>>()
        val rings = Channel<Unit>(Channel.CONFLATED)
        val flying = HashMap<DownloadStep.Load, LoadSink>()
        while (true) {
            while (true) {
                val (load, end) = ends.poll() ?: break
                flying -= load
                plan.tell(load, end)
            }
            val step = if (flying.size < MOST_AT_ONCE) plan.next(now) else DownloadStep.Wait(until = null)
            when (step) {
                is DownloadStep.Load -> {
                    val sink = if (step.isFile) FileSink(step, File(folder.files, step.name)) else MemorySink(step)
                    flying[step] = sink
                    val _ = launch {
                        ends += step to sink.fill(onVersion.takeIf { step.isFile })
                        val _ = rings.trySend(Unit)
                    }
                }
                is DownloadStep.Write -> onDisk { File(folder.files, step.name).replace { it.write(step.body) } }
                is DownloadStep.Delete -> File(folder.files, step.name).delete()
                is DownloadStep.Wait -> {
                    val free = free() // before the other one, which takes its room from this
                    val progress = plan.progress(flying.values.sumOf(LoadSink::arriving), free)
                    // The size of a stream is a guess, and the first ones can be far off.
                    if (!progress.fits && progress.fraction > SURE) throw XvpException.Download(DownloadProblem.Space)
                    onProgress(progress)
                    val left = step.until?.let { (it - now).coerceAtLeast(1.milliseconds) } ?: Duration.INFINITE
                    val _ = withTimeoutOrNull(minOf(left, TICK)) { rings.receive() }
                }
                is DownloadStep.Stop -> throw step.error
                DownloadStep.Complete -> return@coroutineScope onProgress(plan.progress(arriving = 0, free()))
            }
        }
    }

    private fun DownloadPlan.tell(load: DownloadStep.Load, end: End) {
        when (end) {
            is End.Read -> received(load, end.body, end.uri ?: load.uri, end.total)
            is End.Stored -> stored(load, end.bytes, end.total)
            is End.Failed -> return failed(load, end.cause, now)
            is End.Refused -> return refused(load, end.status, end.headers, now)
            End.Damaged -> return damaged(load, now)
            is End.Broken -> throw end.error
        }
        arrivals++
    }

    /** Asks the loader for it, and says how that went. */
    private suspend fun LoadSink.fill(onVersion: ((String?) -> Unit)? = null): End =
        try {
            loader.load(load.request(entry.media), this)
            if (verdict == null) onVersion?.invoke(version)
            end()
        } catch (error: Exception) {
            // Whatever a loader throws after it was cancelled means nothing.
            currentCoroutineContext().ensureActive()
            verdict ?: End.Failed(error)
        } finally {
            close()
        }

    private companion object {
        /** As many as a browser. More only take the network from each other. */
        const val MOST_AT_ONCE = 4

        val TICK = 500.milliseconds

        /** From here on the size is right enough to say that the disk is too small. */
        const val SURE = 0.05f

        /** After a server is gone. The rules have tried again for some seconds already. */
        val PAUSES = listOf(10.seconds, 30.seconds, 1.minutes, 2.minutes, 5.minutes)

        /** Before each try for a picture or subtitles. The film waits for them, so it is not for long. */
        val EXTRA_PAUSES = listOf(Duration.ZERO, 5.seconds, 20.seconds)
    }
}

/** Whether another try can have a better end. */
private val End.canPass: Boolean
    get() = this !is End.Stored && (this !is End.Refused || XvpException.Http(status).canRetry)

/** Whether nobody has to do anything but wait. */
private val XvpException.canPass: Boolean
    get() = (this is XvpException.Network || this is XvpException.Http) && canRetry

/** Whatever goes wrong in [block] is the disk and not the network. */
internal inline fun <T> onDisk(block: () -> T): T =
    try {
        block()
    } catch (error: IOException) {
        throw error.asXvpException()
    }
