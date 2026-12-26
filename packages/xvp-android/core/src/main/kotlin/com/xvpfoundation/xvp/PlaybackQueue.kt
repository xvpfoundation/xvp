package com.xvpfoundation.xvp

import androidx.compose.runtime.Immutable
import java.util.Objects

/** What plays, what came before and what comes next. */
@Immutable
public class PlaybackQueue(
    items: List<Media> = emptyList(),
    index: Int = if (items.isEmpty()) -1 else 0,
    /** What follows after an item, or after the last one. */
    public val repeat: Repeat = Repeat.Off,
    /** Whether [items] are mixed. [XvpPlayer.setShuffled] brings the old order back. */
    public val isShuffled: Boolean = false,
) {
    /** In the order in which they play, also when it is shuffled. An item can be there twice, such as a song. */
    public val items: List<Media> = items.frozen()

    /** The place of [current] in [items], or -1 if the queue is empty. Out of range becomes the nearest one. */
    public val index: Int = if (this.items.isEmpty()) -1 else index.coerceIn(this.items.indices)

    /** The item that is open. Null if the queue is empty. */
    public val current: Media?
        get() = items.getOrNull(index)

    /** What [XvpPlayer.next] opens. Null hides the button. */
    public val next: Media?
        get() = items.getOrNull(index + 1) ?: items.firstOrNull().takeIf { repeat == Repeat.All }

    /** The item before. Null at the start, unless the queue repeats. */
    public val previous: Media?
        get() = items.getOrNull(index - 1) ?: items.lastOrNull().takeIf { repeat == Repeat.All }

    override fun equals(other: Any?): Boolean =
        this === other ||
            other is PlaybackQueue &&
                index == other.index &&
                repeat == other.repeat &&
                isShuffled == other.isShuffled &&
                items == other.items

    override fun hashCode(): Int = Objects.hash(items, index, repeat, isShuffled)

    /** Names only the item that is open, because a queue can have hundreds. */
    override fun toString(): String =
        "PlaybackQueue(size=${items.size}, index=$index, current=$current, repeat=$repeat, isShuffled=$isShuffled)"
}

/** What follows after an item, or after the last one. */
public enum class Repeat {
    /** The next item, and after the last one nothing. */
    Off,

    /** The same item again. */
    One,

    /** The next item, and after the last one the first. */
    All,
}
