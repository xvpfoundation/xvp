package com.xvpfoundation.xvp

import kotlin.math.abs
import kotlin.random.Random

/** One place in the queue. The same item can have two of them. */
internal class Entry(
    /** What the app has given. */
    private val given: Media,
    /** Stays the same while the item gets another title or address. */
    val key: Key = Key(),
) {
    /** What plays: the same with the [Key.files]. */
    val media: Media =
        key.files.filter { it !in given.subtitles }.let { new ->
            if (new.isEmpty()) given else given.copy(subtitles = given.subtitles + new)
        }

    /** Whether the app means this one, with or without the files that came later. */
    fun isOf(media: Media): Boolean = media == given || media == this.media

    fun adding(file: SubtitleFile): Entry {
        key.files += file
        return Entry(given, key)
    }

    class Key {
        /** Whether it has played to its end. From then on it begins at its beginning, and no longer at [Media.start]. */
        var hasEnded = false

        /** What [XvpPlayer.addSubtitles] has brought. An app that gives the item once more knows nothing of it. */
        var files = emptyList<SubtitleFile>()

        /** What its file is called on this device. */
        var name: String? = null
    }
}

/** What plays, what has played and what comes next, with all rules of the queue. Each change makes a new one. */
internal class PlayOrder
private constructor(
    /** In the order in which they play. */
    private val entries: List<Entry>,
    /** The same entries in the order in which the app has given them. */
    private val given: List<Entry>,
    /** What the app sees of it. */
    val queue: PlaybackQueue,
) {
    constructor() : this(emptyList(), emptyList(), PlaybackQueue())

    val size: Int
        get() = entries.size

    val index: Int
        get() = queue.index

    val current: Entry?
        get() = entries.getOrNull(index)

    /** The places of the [queue], in the order in which the app has given its items. */
    val places: List<Int>
        get() {
            val places = entries.withIndex().associate { (at, entry) -> entry.key to at }
            return given.map { places.getValue(it.key) }
        }

    /** The place of what [XvpPlayer.next] opens, or null. */
    val next: Int?
        get() = (index + 1).takeIf { it < size } ?: 0.takeIf { size > 0 && queue.repeat == Repeat.All }

    /** The place of the item before, or null. */
    val previous: Int?
        get() = (index - 1).takeIf { it >= 0 } ?: (size - 1).takeIf { size > 0 && queue.repeat == Repeat.All }

    /** The place of what plays when the current item has ended, or null. That can be the same item again. */
    val following: Int?
        get() = if (queue.repeat == Repeat.One && size > 0) index else next

    operator fun get(index: Int): Entry = entries[index]

    /** The queue goes to another place. */
    fun at(index: Int): PlayOrder = with(index = index)

    fun repeating(repeat: Repeat): PlayOrder = with(repeat = repeat)

    /** Mixes what comes after the current item, or brings back the order of the app. */
    fun shuffled(isShuffled: Boolean, random: Random): PlayOrder =
        when {
            isShuffled == queue.isShuffled -> this
            isShuffled -> with(entries = mixed(entries, index, random), isShuffled = true)
            else -> with(entries = given, index = given.indexOfFirst { it.key === current?.key }, isShuffled = false)
        }

    /** Nothing is left but how the next queue plays. */
    fun emptied(): PlayOrder = with(emptyList(), emptyList(), index = -1)

    /**
     * Other items take the place of all these, and there is at least one. If the new current item has the ID of the old one,
     * it is the same and keeps its [Entry.key].
     *
     * @param places what [places] said when the [items] were here before. They are mixed already then
     */
    fun replaced(items: List<Media>, index: Int, random: Random, places: List<Int>? = null): PlayOrder {
        val here = index.coerceIn(items.indices)
        val same = current?.takeIf { it.media.id == items[here].id }
        // Whoever opens the same again, such as after a rotation, changes nothing, and mixes nothing anew. An app can also
        // have read the list from the queue, where it is mixed.
        fun List<Entry>.isSame() = this[here].key === same?.key && items.indices.all { this[it].isOf(items[it]) }
        if (items.size == size && (given.isSame() || entries.isSame())) return this
        val new = items.mapIndexed { at, media -> if (at == here && same != null) Entry(media, same.key) else Entry(media) }
        val given = places?.map(new::get) ?: new
        return when {
            // Somebody can have switched it off since then.
            !queue.isShuffled -> with(given, given, given.indexOf(new[here]))
            places != null -> with(new, given, here)
            else -> with(mixed(new, here, random), new, here)
        }
    }

    /** The app has changed the queue. [items] are in the order in which they play, and there is at least one. */
    fun edited(items: List<Media>): Edited {
        // An item that is there twice keeps its places from the front to the back. Only the current one looks for the
        // nearest place.
        val here = current?.let { nearest(items, it.media.id) }
        val old = HashMap<String, ArrayDeque<Entry>>()
        entries.forEachIndexed { at, entry ->
            if (at != index) old.getOrPut(entry.media.id, ::ArrayDeque).add(entry)
        }
        val entries =
            items.mapIndexed { at, media ->
                val entry = if (at == here) current else old[media.id]?.removeFirstOrNull()
                when {
                    entry == null -> Entry(media)
                    entry.isOf(media) -> entry
                    else -> Entry(media, entry.key)
                }
            }
        val given = if (queue.isShuffled) given(entries) else entries
        val follower = if (here == null) follower(items) else null
        return Edited(
            order = with(entries, given, here ?: follower ?: entries.lastIndex),
            isCurrentGone = here == null,
            isAtEnd = here == null && follower == null,
        )
    }

    /** The current item gets one more [file]. */
    fun adding(file: SubtitleFile): PlayOrder {
        val new = current?.adding(file) ?: return this
        fun List<Entry>.changed() = map { if (it.key === new.key) new else it }
        return with(entries.changed(), given.changed())
    }

    /** What [edited] has made. */
    class Edited(
        val order: PlayOrder,
        /** Whether the item that was open is no longer in the queue. Then [order] is at the one that comes next. */
        val isCurrentGone: Boolean,
        /** Whether nothing comes next, because the item that is gone was the last one. */
        val isAtEnd: Boolean,
    )

    /** The current item is not in [items]. This is the place of the one that came after it, or null at the end. */
    private fun follower(items: List<Media>): Int? {
        val ids = items.mapTo(HashSet()) { it.id }
        val later = entries.drop(index + 1).firstOrNull { it.media.id in ids }
        if (later != null) return nearest(items, later.media.id)
        // Perhaps something else has taken its place.
        val earlier = entries.take(maxOf(index, 0)).lastOrNull { it.media.id in ids }
        val place = if (earlier == null) 0 else items.indexOfLast { it.id == earlier.media.id } + 1
        return place.takeIf { it < items.size } ?: 0.takeIf { queue.repeat == Repeat.All }
    }

    /** The place of the item that is nearest to the current one. */
    private fun nearest(items: List<Media>, id: String): Int? =
        items.indices.filter { items[it].id == id }.minByOrNull { abs(it - index) }

    /**
     * The order of the app, after a change of the mixed one. What is new stands behind the item that is in front of it in
     * the mixed order, or in front of all that is old there.
     */
    private fun given(entries: List<Entry>): List<Entry> {
        val old = given.mapTo(HashSet()) { it.key }
        val followers = HashMap<Entry.Key?, MutableList<Entry>>()
        var before: Entry.Key? = null
        for (entry in entries) {
            if (entry.key in old) before = entry.key
            followers.getOrPut(before, ::ArrayList).add(entry)
        }
        val first = entries.firstOrNull { it.key in old }?.key
        return buildList(entries.size) {
            if (first == null) followers[null]?.let(::addAll)
            for (entry in given) {
                if (entry.key === first) followers[null]?.let(::addAll)
                followers[entry.key]?.let(::addAll)
            }
        }
    }

    private fun with(
        entries: List<Entry> = this.entries,
        given: List<Entry> = this.given,
        index: Int = this.index,
        repeat: Repeat = queue.repeat,
        isShuffled: Boolean = queue.isShuffled,
    ): PlayOrder {
        // The same list again if it says the same, so that an app sees at once that nothing has changed in it.
        val items = if (entries === this.entries) queue.items else entries.map { it.media }
        val queue = PlaybackQueue(if (items == queue.items) queue.items else items, index, repeat, isShuffled)
        return PlayOrder(entries, given, queue)
    }
}

/** Mixes [entries] behind the one at [index]. */
private fun mixed(entries: List<Entry>, index: Int, random: Random): List<Entry> =
    entries.take(index + 1) + entries.drop(index + 1).shuffled(random)
