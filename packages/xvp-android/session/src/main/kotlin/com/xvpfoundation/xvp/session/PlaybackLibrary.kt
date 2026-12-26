package com.xvpfoundation.xvp.session

import android.content.Context
import androidx.compose.runtime.Immutable
import com.xvpfoundation.xvp.PlaybackQueue
import java.util.Objects
import kotlin.coroutines.cancellation.CancellationException

/**
 * What cars, watches and the media controls of Android can choose from while your app has no screen. It also brings the
 * last item back: after a restart of the device, and when somebody presses "play" on a headset while the app is not
 * running.
 *
 * There are two steps. The `Application` is a [PlaybackLibraryHost], and a file in `res/values` switches it on:
 * ```xml
 * <bool name="xvp_library">true</bool>
 * ```
 *
 * All functions are called on the main thread. An exception ends only what was asked for, and the log says so.
 */
public interface PlaybackLibrary {

    /** The session that plays what somebody chooses. Make it with the first call and keep it. */
    public val session: PlaybackSession

    /** What is in a folder. Null asks for the top, of which cars show the first four as tabs if they are folders. */
    public suspend fun children(parentId: String?): List<LibraryItem>

    /** What plays when somebody chooses an item, such as the whole album from this song on. Null if it is gone. */
    public suspend fun queue(itemId: String): PlaybackQueue?

    /** What played last. With it Android offers to go on. Null if there is nothing. */
    public suspend fun lastPlayed(): PlaybackQueue? = null

    /** What fits to words that somebody has said. The first one that is no folder plays. */
    public suspend fun search(query: String): List<LibraryItem> = emptyList()

    /**
     * Whether this app may look into the library. Android itself is not asked about, nor are apps that it trusts with the
     * media controls of the device, such as Android Auto. Compare the signature of others: a name alone proves nothing.
     */
    public fun allows(packageName: String, uid: Int): Boolean = false
}

/** An `Application` with a [PlaybackLibrary]. Android can start the app for it alone. */
public interface PlaybackLibraryHost {
    /** The same one each time. */
    public val library: PlaybackLibrary
}

/** A line in the library: something to play, or a folder. */
@Immutable
public class LibraryItem(
    /** What [PlaybackLibrary.queue] and [PlaybackLibrary.children] get. Other apps see it, so put no secret into it. */
    public val id: String,
    /** The first line. */
    public val title: String,
    /** The second line, such as who sings. Null for none. */
    public val subtitle: String? = null,
    /** The address of a picture. Cars load only `content` and `android.resource`. */
    public val artwork: String? = null,
    /** Whether it opens with [PlaybackLibrary.children]. If not, it plays with [PlaybackLibrary.queue]. */
    public val isFolder: Boolean = false,
) {
    override fun equals(other: Any?): Boolean =
        this === other ||
            other is LibraryItem &&
                id == other.id &&
                title == other.title &&
                subtitle == other.subtitle &&
                artwork == other.artwork &&
                isFolder == other.isFolder

    override fun hashCode(): Int = Objects.hash(id, title, subtitle, artwork, isFolder)

    override fun toString(): String = "LibraryItem(id=$id, isFolder=$isFolder)"
}

/** Whether the app has switched its library on. */
internal val Context.hasLibrary: Boolean
    get() = resources.getBoolean(R.bool.xvp_library)

/** The library of the app, if it has done both steps. The log says which one is missing. */
internal fun Context.library(): PlaybackLibrary? {
    if (!hasLibrary) return null
    val host = applicationContext as? PlaybackLibraryHost
    if (host == null) logWarning("xvp_library is true, but the Application is no PlaybackLibraryHost")
    return host?.library
}

/** Asks the library of the app for something. Null if it fails, which must not end more than this. */
internal suspend fun <T> PlaybackLibrary.ask(question: suspend PlaybackLibrary.() -> T): T? =
    try {
        question()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        logWarning("The library has failed", error)
        null
    }
