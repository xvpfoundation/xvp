@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.DownloadCopy
import com.xvpfoundation.xvp.DownloadPlan
import com.xvpfoundation.xvp.DownloadPlanner
import com.xvpfoundation.xvp.DownloadProblem
import com.xvpfoundation.xvp.DownloadProgress
import com.xvpfoundation.xvp.DownloadStep
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.RequestPurpose
import com.xvpfoundation.xvp.StoredFile
import com.xvpfoundation.xvp.XvpException
import java.io.IOException
import kotlin.time.Duration

/** Stands for Rust, which has no library for the JVM. It knows only films, and stores them in pieces of [PIECE] bytes. */
internal class FakePlanner : DownloadPlanner {

    override fun begin(
        media: Media,
        maxHeight: Int?,
        audioLanguages: List<String>,
        subtitleLanguages: List<String>,
    ): DownloadPlan = FakePlan(media.uri, media.uri, isNew = true)

    override fun resume(state: ByteArray): DownloadPlan? {
        val (source, address) = state.decodeToString().lines().takeIf { it.size == 3 } ?: return null
        return FakePlan(source, address, isNew = false)
    }

    override fun finished(state: ByteArray): DownloadCopy? {
        val (source, _, size) = state.decodeToString().lines()
        val total = size.toLongOrNull() ?: return null
        return object : DownloadCopy {
            override fun find(uri: String, range: LongRange?): StoredFile? {
                if (pathOf(uri) != pathOf(source)) return null
                val wanted = range?.let { it.first..minOf(it.last, total - 1) } ?: 0..<total
                val parts = pieces(total).mapNotNull { (name, piece) ->
                    val part = maxOf(piece.first, wanted.first)..minOf(piece.last, wanted.last)
                    if (part.isEmpty()) null
                    else StoredFile.Part(name, part.first - piece.first..part.last - piece.first)
                }
                return StoredFile(total, parts)
            }

            override fun close() = Unit
        }
    }

    companion object {
        const val PIECE = 1000L

        fun pieces(total: Long): Map<String, LongRange> =
            (0..<total step PIECE).associate { "film-$it" to it..minOf(it + PIECE, total) - 1 }
    }
}

private class FakePlan(private val source: String, private var address: String, isNew: Boolean) : DownloadPlan {
    private val steps = ArrayDeque<DownloadStep>()
    private val folder = HashMap<String, Long>()
    private var total: Long? = null
    private var asksForSize = true
    private val missing = LinkedHashMap<String, LongRange>()
    private var bytes = 0L
    private var error: XvpException? = null
    private var isComplete = false

    init {
        if (isNew) write()
    }

    private fun write() {
        val size = if (isComplete) "$total" else ""
        steps += DownloadStep.Write(DownloadPlanner.STATE, "$source\n$address\n$size".encodeToByteArray())
    }

    override fun found(name: String, bytes: Long) {
        folder[name] = bytes
    }

    override fun renew(uri: String) {
        if (uri == address) return
        address = uri
        write()
    }

    override fun next(now: Duration): DownloadStep {
        error?.let {
            error = null
            asksForSize = total == null
            total?.let(::plan)
            return DownloadStep.Stop(it)
        }
        steps.removeFirstOrNull()?.let { return it }
        if (asksForSize) {
            asksForSize = false
            return DownloadStep.Load("head.0", address, 0L..9, RequestPurpose.Manifest, isFile = false)
        }
        val (name, range) = missing.entries.firstOrNull() ?: return end()
        missing.remove(name)
        return DownloadStep.Load(name, address, range, RequestPurpose.Media, isFile = true)
    }

    private fun end(): DownloadStep {
        val total = total
        if (total == null || bytes < total) return DownloadStep.Wait(until = null)
        if (isComplete) return DownloadStep.Complete
        isComplete = true
        write()
        return steps.removeFirst()
    }

    private fun plan(total: Long) {
        this.total = total
        val pieces = FakePlanner.pieces(total)
        bytes = 0
        missing.clear()
        for ((name, range) in pieces) {
            if (folder[name] == range.last - range.first + 1) bytes += folder.getValue(name) else missing[name] = range
        }
        for (name in folder.keys - pieces.keys) steps += DownloadStep.Delete(name)
        folder.keys.retainAll(pieces.keys)
    }

    override fun received(load: DownloadStep.Load, body: ByteArray, uri: String, total: Long?) {
        check(total == null || total >= 0) { "Rust has only numbers without a sign here" }
        if (body.decodeToString().startsWith("live")) error = XvpException.Download(DownloadProblem.Live)
        else if (total == null) error = XvpException.Download(DownloadProblem.Length)
        else plan(total)
    }

    override fun stored(load: DownloadStep.Load, bytes: Long, total: Long?) {
        folder[load.name] = bytes
        this.bytes += bytes
    }

    override fun failed(load: DownloadStep.Load, cause: Exception, now: Duration) {
        error = cause as? XvpException ?: XvpException.Network(cause = cause as? IOException ?: throw cause)
    }

    override fun refused(load: DownloadStep.Load, status: Int, headers: Map<String, String>, now: Duration) {
        check(status in 0..0xFFFF) { "Rust has only numbers without a sign here" }
        error = XvpException.Http(status, load.purpose)
    }

    override fun damaged(load: DownloadStep.Load, now: Duration) {
        error = XvpException.Damaged(load.name)
    }

    override fun progress(arriving: Long, free: Long): DownloadProgress {
        val total = total
        val here = bytes + arriving
        return DownloadProgress(here, total, total?.let { here.toFloat() / it } ?: 0f, (total ?: 0) - here <= free)
    }

    override fun close() = Unit
}
