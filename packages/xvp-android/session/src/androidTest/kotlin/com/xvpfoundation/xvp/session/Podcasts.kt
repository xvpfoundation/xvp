package com.xvpfoundation.xvp.session

import android.app.Activity
import android.app.Application
import android.content.Context
import com.xvpfoundation.xvp.AudioContent
import com.xvpfoundation.xvp.AudioOptions
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackQueue
import com.xvpfoundation.xvp.ResumeStore
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.time.Duration.Companion.seconds

// The example of the README, word for word. The tests of the background play with it.

/** One for the whole app, so an episode goes on when its screen is gone. */
class Podcasts(context: Context) {
    val player = XvpPlayer(
        context,
        audio = AudioOptions(AudioContent.Speech),
        resumeStore = ResumeStore.onDisk(context),
    )
    val session = PlaybackSession(
        context,
        player,
        buttons = listOf(SessionButton.seekBack(10.seconds), SessionButton.seekForward(30.seconds)),
    )
}

class PodcastLibrary(private val shows: Shows, override val session: PlaybackSession) : PlaybackLibrary {

    override suspend fun children(parentId: String?): List<LibraryItem> =
        if (parentId == null) {
            shows.all().map { LibraryItem(it.id, it.title, isFolder = true) }
        } else {
            shows.episodes(parentId).map { LibraryItem(it.id, it.title.orEmpty(), it.artist) }
        }

    override suspend fun queue(itemId: String): PlaybackQueue? {
        val episodes = shows.episodesBeside(itemId)
        val index = episodes.indexOfFirst { it.id == itemId }
        return if (index < 0) null else PlaybackQueue(episodes, index)
    }

    override suspend fun lastPlayed(): PlaybackQueue? = shows.lastEpisode()?.let { queue(it.id) }
}

class PodcastApp : Application(), PlaybackLibraryHost {
    val podcasts by lazy { Podcasts(this) }
    override val library by lazy { PodcastLibrary(Shows(), podcasts.session) }
}

class PodcastActivity : Activity()

/** What there is to hear. */
class Shows {
    class Show(val id: String, val title: String)

    fun all() = listOf(Show("show", "A show"))

    fun episodes(show: String): List<Media> = if (show == "show") episodes else emptyList()

    fun episodesBeside(id: String): List<Media> = if (episodes.any { it.id == id }) episodes else emptyList()

    fun lastEpisode(): Media? = episodes[1]

    private val episodes =
        listOf("1", "2", "3").map {
            Media("file:///android_asset/Episode.m4a", id = it, title = "Episode $it", artist = "A show")
        }
}
