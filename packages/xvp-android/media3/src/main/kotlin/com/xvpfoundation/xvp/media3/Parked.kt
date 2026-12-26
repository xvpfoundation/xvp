package com.xvpfoundation.xvp.media3

import kotlin.time.Duration

/**
 * A list that waits for `prepare`, or that `stop` has left behind. Media3 shows it and lets the app change it. XVP knows
 * nothing of it: it opens what it is given at once. So this is only there while the player is empty.
 *
 * @param entries in the order in which they play
 * @param position from the start of the item. Null for where the item wants to begin
 * @param wasOpen whether the player had it. One that it never had is mixed when it opens, and not before
 * @param given the same in the order of the app, while the list is mixed
 */
internal class Parked(
    val entries: List<Entry>,
    val index: Int = 0,
    val position: Duration? = null,
    private val wasOpen: Boolean = false,
    private val given: List<Entry>? = null,
) {
    /** The places of [entries] in the order of the app. Null if the player decides whether to mix them. */
    val places: List<Int>?
        get() {
            val given = given ?: return null
            val places = entries.withIndex().associate { (at, entry) -> entry.uid to at }
            return given.map { places.getValue(it.uid) }
        }

    fun at(index: Int, position: Duration?): Parked = Parked(entries, index, position, wasOpen, given)

    /** Stays at the same item. If that is gone, it goes to the one that has its place now. */
    fun edited(change: (List<Entry>) -> List<Entry>): Parked {
        val changed = change(entries)
        // Whatever comes into an empty list was never open.
        if (changed.isEmpty()) return Parked(changed)
        val given = given?.let { given(it, changed) }
        val stays = changed.placeOf(entries.getOrNull(index))
        return if (stays >= 0) Parked(changed, stays, position, wasOpen, given)
        else Parked(changed, index.coerceIn(changed.indices), position = null, wasOpen, given)
    }

    /** Mixes what comes after the current item, or brings back the order of the app, as the player does. */
    fun shuffled(isShuffled: Boolean): Parked =
        when {
            !wasOpen || isShuffled == (given != null) -> this
            given == null -> {
                val mixed = entries.take(index + 1) + entries.drop(index + 1).shuffled()
                Parked(mixed, index, position, wasOpen, given = entries)
            }
            else -> Parked(given, maxOf(given.placeOf(entries.getOrNull(index)), 0), position, wasOpen)
        }
}

private fun List<Entry>.placeOf(entry: Entry?): Int = indexOfFirst { it.uid === entry?.uid }

/**
 * The order of the app after a change of the [mixed] one, by the rule of the player: what is new stands behind the item
 * that is in front of it in the mixed order, or in front of all that is old there.
 */
private fun given(old: List<Entry>, mixed: List<Entry>): List<Entry> {
    val known = old.mapTo(HashSet()) { it.uid }
    var neighbor = mixed.firstOrNull { it.uid in known }?.uid ?: return mixed
    val groups =
        mixed.groupBy {
            if (it.uid in known) neighbor = it.uid
            neighbor
        }
    return old.flatMap { groups[it.uid].orEmpty() }
}
