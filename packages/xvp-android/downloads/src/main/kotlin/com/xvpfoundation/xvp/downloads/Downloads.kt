@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.downloads

import android.app.Application
import android.content.Context
import com.xvpfoundation.xvp.DownloadPlanner
import com.xvpfoundation.xvp.DownloadProgress
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaLoader
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.downloads.DownloadStatus.Done
import com.xvpfoundation.xvp.downloads.DownloadStatus.Failed
import com.xvpfoundation.xvp.downloads.DownloadStatus.Paused
import com.xvpfoundation.xvp.downloads.DownloadStatus.Running
import com.xvpfoundation.xvp.downloads.DownloadStatus.Waiting
import java.io.File
import java.io.IOException
import kotlin.time.TimeSource
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * Keeps media on the device: files, and streams on demand with HLS, DASH or Smooth Streaming. Downloads go on when the
 * app is closed, after a restart and after a lost connection.
 *
 * Make one for the app, and let the [Application] implement [DownloadsHost], so that Android can go on with it when the
 * app does not run. Give [loader] to your player: then the same [Media] plays from the disk where it can.
 *
 * From Android 14 on, this is a data transfer that the viewer has started, and before that a service in the foreground.
 * Both show a notification, for which the viewer has to allow `POST_NOTIFICATIONS` since Android 13. Without it the
 * downloads go on all the same. Call [add] and [resume] while somebody sees the app, because Android allows neither from
 * the background. What was asked for there waits until the app is opened. After a restart of the device, downloads go on
 * by themselves from Android 14 on, and before that once the app uses its [Downloads] again.
 *
 * The [Media] is kept as well, with its headers.
 */
public class Downloads
internal constructor(
    private val directory: File,
    private val upstream: MediaLoader,
    private val planner: DownloadPlanner,
    private val network: Flow<Connection>,
    private val disk: CoroutineDispatcher,
    private val clock: TimeSource,
    private val free: () -> Long,
    carrier: (Downloads) -> Carrier,
) {
    /**
     * @param upstream where bytes come from that are not here yet
     * @param directory one that no other [Downloads] uses. The default one is left out of backups
     */
    public constructor(
        context: Context,
        upstream: MediaLoader = MediaLoader.System,
        directory: File = File(context.noBackupFilesDir, "xvp-downloads"),
    ) : this(
        directory,
        upstream,
        DownloadPlanner.of(context),
        context.network(),
        Dispatchers.IO,
        TimeSource.Monotonic,
        directory::getUsableSpace,
        { downloads -> AndroidCarrier(context.applicationContext, downloads) },
    )

    private val carrier = carrier(this)
    private val scope = CoroutineScope(SupervisorJob() + disk)

    /** What the app wants, one after the other. The first of all is to read the disk. */
    private val wishes = Channel<suspend () -> Unit>(Channel.UNLIMITED)

    /** The oldest first. Null until the disk is read. */
    private val entries = MutableStateFlow<List<Entry>?>(null)

    private val published = MutableStateFlow<List<Download>>(emptyList())

    /** Only one goes on at a time, whoever asks for it. */
    private val turn = Mutex()

    /** The [Entry.id] of the one that has open files. */
    private val open = MutableStateFlow<String?>(null)

    /** What was asked for, the oldest first. Empty for a moment, until the list is read from the disk. */
    public val items: StateFlow<List<Download>>
        get() = published

    /**
     * Takes bytes from the disk once all of the media is there, and from `upstream` where the disk has none. It knows the
     * download by the [Media.id], so give the player the same one, with the address that it had in [add] at first or
     * the last time. Subtitles and the artwork of the [Media] are there as well, if their servers had them.
     *
     * What a player has opened before that stays with `upstream`, and needs a network, until it is opened again. Only a
     * film in a file goes on from the disk by itself, unless its server says with a strong `ETag` that it is another one.
     */
    public val loader: MediaLoader
        get() = stored

    private val stored = StoredLoader(planner, upstream, entries, ::folderOf, ::lose, ::clear)

    /** The names of the folders whose download is removed, but that a player still reads. Only for [wishes]. */
    private val leaving = mutableSetOf<String>()

    init {
        val _ = scope.launch {
            change { read() }
            for (wish in wishes) wish()
        }
        carryOn()
    }

    /**
     * Downloads [media]. If its [Media.id] is there already, it goes on, with a new address if there is one, and with
     * the new [DownloadOptions.needsUnmetered]. Quality and languages stay as they were. For others, [remove] it first.
     * What is there already plays all the while, also if new artwork or new subtitles have to come.
     */
    public fun add(media: Media, options: DownloadOptions = DownloadOptions()): Unit = wish {
        if (find(media.id) == null) {
            val number = (entries.value.orEmpty().maxOfOrNull { it.number } ?: 0) + 1
            val folder = generateSequence(media.id) { "$it again" }.map(Folder::nameOf).first { it !in leaving }
            insert(Entry(media, media.uri, options, number, folder = folder))
            return@wish
        }
        update(media.id) {
            val new = it.copy(media = media).extras().map(Extra::name) - it.extras().map(Extra::name).toSet()
            it.copy(
                media = media,
                options = it.options.with(options.needsUnmetered),
                status =
                    when {
                        it.status == Running || it.status == Done && new.isEmpty() -> it.status
                        else -> Waiting
                    },
            )
        }
    }

    /**
     * Stops the download with this [Media.id] until [resume]. What is there stays. One that is done or has failed stays
     * as it is.
     */
    public fun pause(id: String): Unit = wish {
        update(id) { if (it.status == Waiting || it.status == Running) it.copy(status = Paused) else it }
    }

    /** Goes on after a pause or a failure. */
    public fun resume(id: String): Unit = wish {
        update(id) { if (it.status == Paused || it.status is Failed) it.copy(status = Waiting) else it }
    }

    /**
     * Stops the download and deletes its files. A player that has it open from the disk can play it to the end, and the
     * files go when it is done with them.
     */
    public fun remove(id: String): Unit = wish {
        val entry = find(id) ?: return@wish
        change { all -> all.filter { it.id != id } }
        awaitClosed(id)
        val folder = folderOf(entry)
        if (stored.remove(entry)) {
            folder.delete()
        } else {
            folder.forget()
            leaving += entry.folder
        }
    }

    /** Nobody reads this folder any more, and its download is removed. */
    private fun clear(entry: Entry): Unit = wish {
        folderOf(entry).delete()
        leaving -= entry.folder
    }

    /** Has Android go on if something waits. */
    internal fun carryOn(): Unit = wish {}

    /** Whether something waits that needs a network that costs nothing, or something that does not. */
    internal fun isWaitingFor(unmetered: Boolean): Boolean =
        entries.value.orEmpty().any { it.status == Waiting && it.options.needsUnmetered == unmetered }

    /** The viewer has stopped the app. Then nothing begins again by itself. */
    internal fun pauseAll(): Unit = wish {
        for (entry in entries.value.orEmpty()) {
            update(entry.id) { if (it.status == Waiting || it.status == Running) it.copy(status = Paused) else it }
        }
    }

    /**
     * Downloads until nothing is [Waiting] any more, and waits for a network in between. If the [Application] is a
     * [DownloadsHost], this happens by itself. Call it only if your app has work in the background already that should do
     * it, such as a worker of WorkManager. Cancel it at any time: what is there stays.
     */
    public suspend fun run(): Unit = run(isPatient = true)

    /** @param isPatient whether to wait for a network. If not, this returns when nothing can go on */
    internal suspend fun run(isPatient: Boolean): Unit = withContext(disk) {
        turn.withLock {
            settle()
            val choices = combine(entries, network) { entries, connection -> choose(entries.orEmpty(), connection) }
            while (true) {
                val choice = choices.first { it != Choice.Later || !isPatient }
                if (choice !is Choice.Go) break
                coroutineScope {
                    val transfer = launch { transfer(choice.id) }
                    val watcher = launch {
                        val _ = choices.first { it != choice }
                        transfer.cancel()
                    }
                    transfer.join()
                    watcher.cancel()
                }
            }
        }
    }

    /** What to do next. */
    private sealed interface Choice {
        /** Each property is a reason to begin anew when it changes. */
        data class Go(val id: String, val media: Media) : Choice

        /** Something waits for another network. */
        data object Later : Choice

        data object Nothing : Choice
    }

    private fun choose(entries: List<Entry>, connection: Connection): Choice {
        val waiting = entries.filter { it.status == Waiting || it.status == Running }
        val allowed = waiting.filter { connection.isOnline && !(it.options.needsUnmetered && connection.isMetered) }
        val next = allowed.find { it.status == Running } ?: allowed.firstOrNull()
        return when {
            next != null -> Choice.Go(next.id, next.media)
            waiting.isNotEmpty() -> Choice.Later
            else -> Choice.Nothing
        }
    }

    /** Loads one until it is done, has failed, or this is cancelled. */
    private suspend fun transfer(id: String) {
        open.value = id
        try {
            // It can have gone in the meantime. Whoever removes it looks at `open` afterwards.
            val entry = find(id) ?: return
            update(id) { if (it.status == Waiting) it.copy(status = Running) else it }
            val folder = folderOf(entry)
            val transfer =
                Transfer(
                    entry,
                    folder,
                    planner,
                    upstream,
                    clock,
                    free,
                    onProgress = { progress ->
                        change { all -> all.map { if (it.id == id) it.with(progress) else it } }
                    },
                    onVersion = { version -> update(id) { it.with(version) } },
                )
            val end =
                try {
                    transfer.run()
                    Done
                } catch (error: XvpException) {
                    Failed(error)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    Failed(XvpException.Internal(error.toString(), error))
                }
            // Who pauses and goes on at once does not disturb it.
            update(id) {
                val isRunning = it.status == Running || it.status == Waiting
                it.copy(status = if (isRunning) end else it.status, isComplete = it.isComplete || end == Done)
            }
        } finally {
            update(id) { if (it.status == Running) it.copy(status = Waiting) else it }
            open.value = null
        }
    }

    // The list, and what the disk has of it.

    private fun read(): List<Entry> =
        // The app may have other things there.
        directory.listFiles { file -> Folder.isName(file.name) }.orEmpty().mapNotNull { Folder(it).read() }.sortedBy { it.number }

    private fun find(id: String): Entry? = entries.value?.find { it.id == id }

    private fun folderOf(entry: Entry) = Folder(File(directory, entry.folder))

    /** Somebody has deleted files of a download, so it has to come once more. */
    private fun lose(entry: Entry) {
        logWarning("Files of a download are gone, so it begins again")
        wish {
            update(entry.id) {
                if (!it.isComplete || it.folder != entry.folder) return@update it
                val status = if (it.status == Done) Waiting else it.status
                it.copy(status = status, bytes = 0, fraction = null, isComplete = false)
            }
        }
    }

    @Synchronized
    private fun change(change: (List<Entry>) -> List<Entry>) {
        val new = change(entries.value.orEmpty())
        entries.value = new
        published.value = new.map(Entry::asDownload)
    }

    /** In one go, because a job that runs already takes it at once and writes about it, too. */
    @Synchronized
    private fun insert(entry: Entry) {
        change { it + entry }
        write(entry)
    }

    @Synchronized
    private fun update(id: String, update: (Entry) -> Entry) {
        val old = find(id)
        change { all -> all.map { if (it.id == id) update(it) else it } }
        val new = find(id)
        if (new != null && new != old) write(new)
    }

    private fun write(entry: Entry) {
        try {
            folderOf(entry).write(entry)
        } catch (error: IOException) {
            // The next try says it if the disk is full, and until then the list is right as long as the app runs.
            logWarning("A download cannot be written down", error)
        }
    }

    private suspend fun awaitClosed(id: String) {
        val _ = open.first { it != id }
    }

    private fun wish(wish: suspend () -> Unit) {
        val _ = wishes.trySend {
            wish()
            val waiting = entries.value.orEmpty().filter { it.status == Waiting }
            if (waiting.isNotEmpty()) carrier.carry(waiting.mapTo(mutableSetOf()) { it.options.needsUnmetered })
        }
    }

    /** Waits until everything has happened that the app has asked for. */
    private suspend fun settle() {
        val isDone = CompletableDeferred<Unit>()
        val _ = wishes.trySend { val _ = isDone.complete(Unit) }
        isDone.await()
    }
}

/** An [Application] that has downloads. Android looks for this when it goes on with them. */
public interface DownloadsHost {
    /** Always the same one. `by lazy` is a good way to make it. */
    public val downloads: Downloads
}

/** Sees to it that [Downloads.run] runs when there is something to do. */
internal fun interface Carrier {
    /** @param unmetered for each download that waits, whether it needs a network that costs nothing */
    fun carry(unmetered: Set<Boolean>)
}

private fun DownloadOptions.with(needsUnmetered: Boolean) =
    DownloadOptions(maxHeight, audioLanguages, subtitleLanguages, needsUnmetered)

private fun Entry.with(progress: DownloadProgress): Entry =
    // A plan that has just been made knows nothing yet, and a bar must not go back for that.
    if (progress.total == null) this
    else copy(bytes = progress.bytes, total = progress.total, fraction = maxOf(progress.fraction, fraction ?: 0f))

/** What one more part says about the [Entry.version]. */
private fun Entry.with(version: String?): Entry {
    val new = version.orEmpty()
    return copy(version = if (this.version == null || this.version == new) new else "")
}
