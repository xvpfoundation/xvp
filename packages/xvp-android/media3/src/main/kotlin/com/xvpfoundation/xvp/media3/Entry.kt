@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.SimpleBasePlayer.MediaItemData
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.PlaybackQueue
import kotlin.time.Duration

/**
 * An item of the list.
 *
 * @param item what the app gave, with everything that XVP has no word for
 * @param uid its name for Media3. A list can have the same media twice, so the ID is not enough
 */
internal class Entry(val media: Media, val item: MediaItem, val uid: Any = Any()) {
    constructor(item: MediaItem) : this(item.media(), item)

    /** What is known of it, also after another item has taken its turn. */
    var details: Details = media.clip.let { clip -> Details(item, range = clip?.takeIf { it.endInclusive.isFinite() }) }
        set(value) {
            if (value != field) data = null
            field = value
        }

    /** The same for Media3. It stays the same object, because a list can be long and only one item changes. */
    private var data: MediaItemData? = null

    fun data(): MediaItemData = data ?: details.data(uid).also { data = it }

    /** Where position zero of Media3 is, in the time of the media. */
    val start: Duration
        get() = details.range?.start ?: media.clip?.start ?: Duration.ZERO

    /** The same place in the list with other media. Media3 sees another item only if the ID is another one. */
    fun replacedBy(media: Media, item: MediaItem): Entry {
        if (media.id != this.media.id) return Entry(media, item)
        val entry = Entry(media, item, uid)
        // With another address or another clip nobody knows any more how long it is.
        if (media.uri == this.media.uri && media.clip == this.media.clip) entry.details = details.copy(item = item)
        return entry
    }

    /** Another item has taken its turn. What only counts for the one that plays can be large, such as a cover. */
    fun leave() {
        details = details.copy(metadata = null, ad = null)
    }
}

/** The queue of the player as entries, which stay the same while the queue changes around them. */
internal class Entries {
    private var items: List<Media>? = null
    private var list: List<Entry> = emptyList()

    /** @param current the one that has played until now. It keeps its name, also if the same media is there twice */
    fun of(queue: PlaybackQueue, current: Any?): List<Entry> {
        if (queue.items === items) return list
        val before = list.groupByTo(HashMap()) { it.media.id }
        val playing = queue.current?.let { media -> before[media.id]?.find { it.uid === current } }
        if (playing != null) before.getValue(playing.media.id) -= playing
        list =
            queue.items.mapIndexed { index, media ->
                val known =
                    if (playing != null && index == queue.index) playing else before[media.id]?.removeFirstOrNull()
                when {
                    known == null -> Entry(media, media.mediaItem())
                    known.media == media -> known
                    else -> known.replacedBy(media, media.mediaItem())
                }
            }
        items = queue.items
        return list
    }

    /** The queue is about to become this. */
    fun expect(entries: List<Entry>) {
        list = entries
        items = null
    }
}
