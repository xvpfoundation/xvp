package com.xvpfoundation.xvp

import android.content.Context
import android.content.res.AssetFileDescriptor
import android.graphics.Typeface
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.view.Surface
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * A player in Rust with all that it needs to open media: it opens files, runs the loads, and says in words of the API
 * what goes wrong. It does not know why somebody plays, or why not.
 *
 * Everything runs on [turn], and so does the [listener]. Only [player], [show] and [route] are for any thread.
 */
internal class Deck(
    private val context: Context,
    private val attributes: AudioAttributes,
    private val loader: MediaLoader,
    private val files: LocalFiles,
    private val isOnline: StateFlow<Boolean>,
    private val scope: CoroutineScope,
    private val turn: CoroutineDispatcher,
    private val listener: Listener,
    private val roles: List<NativePlayer.Role> = NativePlayer.Role.entries,
) {
    /** See the functions with the same names in [PlayerEngine.Listener]. */
    interface Listener {
        fun onNews(news: News)

        fun onFailed(item: Int, number: Int, error: XvpException)

        fun onRecovered(item: Int, error: XvpException)

        fun onUseless(news: News.Useless, error: XvpException)
    }

    /** Null before the first item, after a mistake, and in the end. */
    @Volatile
    var player: NativePlayer? = null
        private set

    /** The same, but also after its end. */
    @Volatile private var last: NativePlayer? = null

    /** Only one thread at a time makes a player, ends it or gives it a surface. */
    private val stage = Any()
    private var host: Host? = null
    private var surface: Surface? = null
    private var device: AudioDeviceInfo? = null

    /** Counts the players in Rust. */
    private var made = 0

    /** Whoever asks for [received] reads it on another thread. */
    @Volatile private var open: Item? = null
    private var next: Item? = null

    /** The open item, also if there is not even a player for it. */
    private var item = 0

    /** The last command that moves it. */
    private var number = 0

    /** Whether it has failed here, and Rust knows nothing of it. */
    private var isLost = false

    /** What comes after an item whose file is not open yet. */
    private var waiting: MutableList<Command>? = null

    /** What Rust has said last about it, and what the listener has heard of that. */
    private var status: News.Status? = null
    private var told: News.Status? = null

    // These count for all items, so a new player has to hear them as well.
    private var volume: Command? = null
    private var audioDelay: Command? = null
    private var effects: Command? = null

    /** So many bytes came over the network for the open item. */
    val received: Long
        get() = open?.received ?: 0

    fun open(media: Media, opening: Opening) {
        leave()
        item = opening.item
        number = opening.item
        isLost = false
        val player = player ?: makePlayer() ?: return
        val prepared = next?.takeIf { it.id == item }
        if (prepared != null) next = null
        val known = opening.resolved()
        val current = prepared ?: newItem(media, known, player)
        current.media = media
        current.opening = known
        current.isPatient.value = false
        open = current
        if (current.isResolved) {
            begin(current)
        } else {
            // What was open falls silent now, and not only when the file is there.
            player.send(Command.Pause)
            waiting = mutableListOf()
            if (prepared == null) resolve(current)
        }
    }

    fun prepare(media: Media, opening: Opening) {
        next?.close()
        val item = newItem(media, opening.resolved(), player ?: return)
        next = item
        if (item.isResolved) begin(item) else resolve(item)
    }

    /** Rust plays the next item already. */
    private fun follow(command: Command.Follow) {
        leave()
        item = command.item
        number = command.number
        open = next?.takeIf { it.id == item }
        next = null
        // The player can have ended in the meantime.
        if (open == null) fail(XvpException.Internal("The next item is gone"))
    }

    fun update(media: Media) {
        open?.media = media
    }

    fun send(command: Command) {
        when (command) {
            is Command.Seek -> number = command.number
            is Command.Step -> number = command.number
            is Command.SetVolume -> volume = command
            is Command.SetAudioDelay -> audioDelay = command
            is Command.SetEffects -> effects = command
            is Command.Prepare -> {
                next?.close()
                next = null
            }
            is Command.Follow -> follow(command)
            Command.Close -> leave()
            is Command.AddSubtitles -> return add(command.script.resolved())
            else -> Unit
        }
        val waiting = waiting
        when {
            waiting != null -> waiting += command
            // Rust says the same if an item has failed there.
            isLost && (command is Command.Seek || command is Command.Step) -> tellFailure()
            else -> player?.send(command)
        }
    }

    /**
     * Whether the device has a network. A stream that broke off waits for one as long as it takes, and goes on at once
     * when it is back. This belongs to no item, so it does not wait until the file of one is open.
     */
    fun setOnline(isOnline: Boolean) {
        player?.send(Command.SetOnline(isOnline))
    }

    private fun add(script: Opening.Script) {
        open?.add(script)
        // Until the file of the item is open, this is a part of what opens it.
        if (waiting == null) player?.send(Command.AddSubtitles(script))
    }

    /** Returns when nobody draws on the last surface any more. */
    fun show(surface: Surface?): Unit =
        synchronized(stage) {
            val last = this.surface
            this.surface = surface
            val player = player
            when {
                player != null -> player.show(surface)
                // The threads of a closed player can still be at work.
                last != null && host != null -> {
                    val _ = Native.awaitFree(last)
                }
            }
        }

    /** Lets the sound go to [device]. Null leaves that to Android. */
    fun route(device: AudioDeviceInfo?): Unit =
        synchronized(stage) {
            this.device = device
            host?.route(device)
        }

    /** Ends the player in Rust and does not wait for that. The rest ends with the [scope]. */
    fun close(): Unit =
        synchronized(stage) {
            player?.close()
            player = null
        }

    /** Waits until its threads have ended. */
    fun awaitClosed() {
        last?.awaitClosed()
    }

    /** Something here or in Rust has gone wrong, and the next item begins with a new player. */
    fun giveUp(error: XvpException.Internal) {
        // Whoever hears of it asks at once how far it was, and only the old player knows that.
        if (item != 0 && !isLost) fail(error)
        close()
        next?.close()
        next = null
    }

    private fun leave() {
        open?.close()
        open = null
        waiting = null
        status = null
        told = null
    }

    /** Null if there cannot be one. */
    private fun makePlayer(): NativePlayer? {
        Native.failure?.let {
            fail(missingLibrary(it))
            return null
        }
        Decoders.announce(context)
        return synchronized(stage) {
            if (!scope.isActive) return null // nobody would close it any more
            val number = ++made
            val host = Host(context, attributes) { news ->
                // An old one can still say something.
                val _ = scope.launch(turn) { if (player != null && number == made) hear(news) }
            }
            host.route(device)
            this.host = host
            val player = NativePlayer(host, roles)
            this.player = player
            last = player
            surface?.let(player::show)
            listOfNotNull(volume, audioDelay, effects, Command.SetOnline(isOnline.value)).forEach(player::send)
            player
        }
    }

    /** An app can also name a file by its path. */
    private fun Opening.resolved(): Opening =
        copy(
            address = LocalFiles.addressOf(address),
            backups = backups.map(LocalFiles::addressOf),
            scripts = scripts.map { it.resolved() },
        )

    private fun Opening.Script.resolved() = copy(address = LocalFiles.addressOf(address))

    private fun newItem(media: Media, opening: Opening, player: NativePlayer): Item {
        val onWait = { val _ = scope.launch(turn) { tellStatus() } }
        return Item(media, opening, loader, files, player, isOnline, onWait, scope)
    }

    /** Opens the file of an item. That can take a while, because another app can have to load it first. */
    private fun resolve(item: Item) {
        val _ = item.scope.launch {
            var file: AssetFileDescriptor? = null
            try {
                file = files.open(item.opening.address)
                withContext(turn) {
                    item.resolve(file)
                    file = null
                    begin(item)
                }
            } catch (error: XvpException) {
                withContext(turn) {
                    item.resolve(error)
                    begin(item)
                }
            } finally {
                file?.close() // nobody has taken it
            }
        }
    }

    /** Tells Rust about an item, now that everything about it is known. */
    private fun begin(item: Item) {
        val player = player ?: return
        val failure = item.failure
        when {
            item === next -> if (failure == null) player.send(Command.Prepare(item.message()))
            item !== open -> Unit // somebody else came in the meantime
            failure != null -> fail(failure)
            else -> {
                player.send(Command.Open(item.message()))
                waiting?.forEach(player::send)
                waiting = null
            }
        }
    }

    private fun loadFont(item: Item, font: News.Font) {
        val _ = item.scope.launch {
            val face = typeface(font.bytes) ?: return@launch
            withContext(turn) {
                if (item !== open && item !== next) return@withContext
                item.fonts[font.family.lowercase()] = face
                item.captions?.let { listener.onNews(it.copy(fonts = item.fonts.toMap())) }
            }
        }
    }

    /** Android 8 takes a file. Build on a worker and never keep the file or use the name from the film for it. */
    private fun typeface(bytes: ByteArray): Typeface? =
        try {
            val file = File.createTempFile("xvp", ".font", context.cacheDir)
            try {
                file.writeBytes(bytes)
                Typeface.Builder(file).build()
            } finally {
                file.delete()
            }
        } catch (_: IOException) {
            null
        } catch (_: RuntimeException) {
            null
        }

    private fun hear(news: News) {
        if (news is News.Mistake) return giveUp(XvpException.Internal(news.detail))
        val item = listOfNotNull(open, next).find { it.id == news.item } ?: return // it is no longer open
        when (news) {
            is News.Fetch -> item.load(news)
            is News.Font -> if (item.media.embeddedFonts && news.family.isNotEmpty()) loadFont(item, news)
            is News.Cues if item.media.embeddedFonts -> {
                item.captions = news.takeIf { it.cues.any { cue -> cue.styles.any { style -> style.family != null } } }
                listener.onNews(news.copy(fonts = item.fonts.toMap()))
            }
            is News.Cancel -> item.cancel(news.id)
            is News.Broken -> item.trouble.broken(XvpException.Output(news.name, news.detail))
            is News.Failed -> listener.onFailed(item.id, news.number, item.trouble.explain(news.problem))
            is News.Declined -> {
                val help = if (news.needsFfmpeg) ". The artifact xvp-android-ffmpeg would most likely play it" else ""
                logWarning("Nothing here plays this: ${news.reason}$help")
                listener.onFailed(item.id, news.number, XvpException.Unsupported(news.missing, news.needsFfmpeg))
            }
            is News.Lost -> listener.onRecovered(item.id, item.trouble.explain(news.problem))
            is News.Useless -> listener.onUseless(news, item.explain(news))
            is News.Recovered -> listener.onRecovered(item.id, XvpException.Output(news.name, news.detail))
            is News.Status if item === open -> {
                status = news
                tellStatus()
            }
            else -> {
                if (news is News.Ready) item.isPatient.value = true
                listener.onNews(news)
            }
        }
    }

    /** Rust does not know that a load waits for a network, and thinks that it is slow. */
    private fun tellStatus() {
        val status = status ?: return
        val isCutOff = status.phase == News.Status.Phase.Buffering && open?.waits == true
        val news = if (isCutOff) status.copy(phase = News.Status.Phase.Reconnecting, attempt = 1) else status
        if (news == told) return
        told = news
        listener.onNews(news)
    }

    /** Ends the open item. */
    private fun fail(error: XvpException) {
        isLost = true
        waiting = null
        player?.send(Command.Close)
        listener.onFailed(item, number, error)
        tellFailure()
    }

    private fun tellFailure(): Unit = listener.onNews(News.Status(item, number, News.Status.Phase.Failed, attempt = 0))
}
