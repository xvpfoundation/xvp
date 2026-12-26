package com.xvpfoundation.xvp.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.annotation.StringRes
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaInspector
import com.xvpfoundation.xvp.PlayerState
import com.xvpfoundation.xvp.XvpException

/** The film that is in the app, and test streams in debug builds. */
fun Context.samples(): List<Media> {
    val film = "file:///android_asset/night-signal.mp4"
    val about = getString(R.string.night_signal_about)
    return listOf(Media(film, title = getString(R.string.night_signal), artist = about)) + TestStreams
}

/** What to call it. The address of a file says nothing. */
val Media.name: String
    get() = title ?: uri.toUri().run { if (scheme == "content") null else lastPathSegment ?: host }.orEmpty()

/** What to call the item that plays. */
val PlayerState.title: String
    get() = metadata.title ?: media?.name.orEmpty()

/** What another app wants to be played: a file or a link that it opens here, or what it shares. */
fun Intent.media(): List<Media> {
    val uris =
        when (action) {
            Intent.ACTION_VIEW -> listOf(data)
            Intent.ACTION_SEND ->
                listOf(
                    IntentCompat.getParcelableExtra(this, Intent.EXTRA_STREAM, Uri::class.java)
                        ?: getStringExtra(Intent.EXTRA_TEXT)?.let { linkIn(it) }
                )
            Intent.ACTION_SEND_MULTIPLE ->
                IntentCompat.getParcelableArrayListExtra(this, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else -> emptyList()
        }
    // A file address of a stranger could mean a file of this app.
    val allowed = uris.filterNotNull().filter { it.scheme == "content" || it.isWeb }
    // A type such as video/* says nothing that the player could use.
    val type = type?.takeUnless { it.endsWith("*") || it == "text/plain" || allowed.size > 1 }
    return allowed.map { Media(it.toString(), mimeType = type) }
}

val Uri.isWeb: Boolean
    get() = scheme == "https" || scheme == "http"

/** Apps share a link with words around it. */
private fun linkIn(text: String): Uri? = Regex("""https?://\S+""").find(text)?.value?.toUri()

/** What somebody has typed, or why it is no address. */
sealed interface Address {
    class Valid(val uri: String) : Address

    class Invalid(@StringRes val reason: Int) : Address

    companion object {
        fun of(text: String): Address {
            val typed = text.trim()
            val uri = (if ("://" in typed) typed else "https://$typed").toUri().normalizeScheme()
            return when {
                !uri.isWeb -> Invalid(R.string.address_scheme)
                uri.host.isNullOrEmpty() || uri.toString().any(Char::isWhitespace) -> Invalid(R.string.address_invalid)
                uri.userInfo != null -> Invalid(R.string.address_password)
                else -> Valid(uri.toString())
            }
        }
    }
}

/** Whether it can be a list of channels or a podcast. Only a look inside tells. */
val List<Media>.canBePlaylist: Boolean
    get() {
        val uri = singleOrNull()?.uri?.toUri() ?: return false
        // The address of a file does not say what it is, and a look into one takes no time.
        return uri.scheme == "content" || ListEndings.any { uri.path.orEmpty().endsWith(it, ignoreCase = true) }
    }

private val ListEndings = listOf(".m3u", ".m3u8", ".pls", ".xspf", ".asx", ".wpl", ".rss", ".xml")

/** What is in the list. A film or a stream stays what it is. */
suspend fun MediaInspector.playlistOf(opened: List<Media>): List<Media> =
    try {
        val media = opened.single()
        // A list in a file can name other files, but nobody has allowed us to open those.
        val found = playlist(media.uri).filter { it.uri.toUri().isWeb }
        found.map { if (it.uri == media.uri) media else it }.ifEmpty { opened }
    } catch (_: XvpException) {
        opened // the player says what is wrong with it
    }
