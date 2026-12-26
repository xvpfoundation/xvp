package com.xvpfoundation.xvp.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.edit
import androidx.core.net.toUri
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.ResumeStore
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/**
 * What was played last, and where the viewer stopped.
 *
 * It is the [ResumeStore] of every player here, so nobody has to ask a player for its position: it tells this store by
 * itself. An app that does not show such a list takes `ResumeStore.onDisk(context)` instead, and needs none of this.
 */
class Library(private val context: Context, private val disk: CoroutineDispatcher = Dispatchers.IO) : ResumeStore {

    /**
     * @property name what it turned out to be called. The [media] stays as it was, because a title there would hide the
     *   songs of a radio station
     * @property position null for the beginning, also if the viewer has seen all of it
     */
    data class Entry(
        val media: Media,
        val name: String? = null,
        val position: Duration? = null,
        val duration: Duration? = null,
    ) {
        /** From 0 to 1. Null if there is nothing to show. */
        val fraction: Float?
            get() = if (position == null || duration == null) null else (position / duration).toFloat().coerceIn(0f, 1f)
    }

    private val file = context.getSharedPreferences("library", Context.MODE_PRIVATE)

    /** The last one first. */
    val entries: StateFlow<List<Entry>>
        field = MutableStateFlow(read())

    /** Puts [items] at the top. */
    suspend fun add(items: List<Media>) =
        withContext(disk) {
            // One after the other, so that Android keeps no permission for what has no place in the list.
            val allowed = items.asSequence().filter { canOpenAgain(it.uri.toUri()) }.take(SIZE).toList()
            val new = allowed.map { Entry(it, nameOf(it.uri.toUri())) }
            change { old ->
                val known = old.associateBy { it.media.id }
                val added = new.map { known[it.media.id]?.copy(media = it.media) ?: it }
                (added + old.filter { entry -> new.none { it.media.id == entry.media.id } }).take(SIZE)
            }
        }

    /**
     * Gives several files their names as titles, because a playlist shows them all. A single one needs none: the player
     * finds out the title of what it plays.
     */
    suspend fun named(items: List<Media>): List<Media> =
        if (items.size == 1) items else items.map { it.copy(title = it.title ?: nameOf(it.uri.toUri())) }

    /** The name of a file that another app keeps, without its ending. Null if that app does not say. */
    suspend fun nameOf(uri: Uri): String? =
        withContext(disk) {
            if (uri.scheme != "content") return@withContext null
            val columns = arrayOf(OpenableColumns.DISPLAY_NAME)
            try {
                context.contentResolver.query(uri, columns, null, null, null)?.use { found ->
                    if (found.moveToFirst()) found.getString(0)?.substringBeforeLast('.') else null
                }
            } catch (_: RuntimeException) {
                null // it allows us nothing, or it has a mistake
            }
        }

    fun remove(entry: Entry) = change { entries -> entries.filter { it.media.id != entry.media.id } }

    /** What only the player finds out. */
    fun learn(state: PlayerState) {
        val id = state.media?.id ?: return
        // The title of a radio station is the song.
        val name = state.metadata.tags["icy-name"] ?: state.metadata.title ?: return
        change(id) { it.copy(name = name) }
    }

    override suspend fun load(mediaId: String): Duration? = entries.value.find { it.media.id == mediaId }?.position

    override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) =
        change(mediaId) {
            it.copy(position = position?.takeIf { place -> place > Duration.ZERO }, duration = duration ?: it.duration)
        }

    /** A file from a picker stays open for the app. One that another app has sent is ours only for now. */
    private fun canOpenAgain(uri: Uri): Boolean {
        if (uri.scheme != "content") return true
        return try {
            context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            true
        } catch (_: SecurityException) {
            false
        }
    }

    /** Android keeps some hundred of these permissions for an app, and then forgets the oldest. */
    private fun forget(uri: Uri) {
        if (uri.scheme != "content") return
        try {
            context.contentResolver.releasePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: SecurityException) {
            // The file is gone, and its permission with it.
        }
    }

    private fun change(id: String, change: (Entry) -> Entry) = change { entries ->
        entries.map { if (it.media.id == id) change(it) else it }
    }

    private fun change(change: (List<Entry>) -> List<Entry>) {
        var old = emptyList<Entry>()
        val new =
            entries.updateAndGet {
                old = it
                change(it)
            }
        if (new == old) return
        file.edit { putString("entries", JSONArray(new.map(::write)).toString()) }
        val kept = new.mapTo(mutableSetOf()) { it.media.uri }
        old.map { it.media.uri }.filterNot(kept::contains).forEach { forget(it.toUri()) }
    }

    private fun write(entry: Entry): JSONObject =
        JSONObject()
            .put("uri", entry.media.uri)
            .put("title", entry.media.title)
            .put("artist", entry.media.artist)
            .put("type", entry.media.mimeType)
            .put("name", entry.name)
            .put("position", entry.position?.inWholeMilliseconds)
            .put("duration", entry.duration?.inWholeMilliseconds)

    private fun read(): List<Entry> {
        val json = JSONArray(file.getString("entries", null) ?: "[]")
        return List(json.length()) { at ->
            json.getJSONObject(at).run {
                fun text(name: String) = if (has(name)) getString(name) else null
                fun time(name: String) = if (has(name)) getLong(name).milliseconds else null
                val media = Media(getString("uri"), title = text("title"), artist = text("artist"), mimeType = text("type"))
                Entry(media, text("name"), time("position"), time("duration"))
            }
        }
    }

    private companion object {
        const val SIZE = 12
    }
}

