package com.xvpfoundation.xvp

import java.io.Serializable

// What the public values share. Each has its `equals`, `hashCode` and `toString` by hand, because a data class cannot
// get a new property without breaking apps. `ValuesTest` finds all classes with @Immutable by itself. It fails if
// `equals`, `hashCode` or `copy` forgets a property, and if `toString` gives away an address, a header or a token.

/**
 * This list as one that nobody can change any more, also not through a cast. It is copied only once: a value that takes
 * the list of another one shares it, and then the two are quickly compared.
 */
internal fun <T> List<T>.frozen(): List<T> =
    when {
        this is FrozenList -> this
        isEmpty() -> emptyList()
        else -> FrozenList(this)
    }

// Serializable, because all exceptions are, and some of ours have a list.
private class FrozenList<T>(items: List<T>) : AbstractList<T>(), RandomAccess, Serializable {
    private val items = ArrayList(items)

    override val size: Int
        get() = items.size

    override fun get(index: Int): T = items[index]
}

/** This map as one that nobody can change any more, also not through a cast. */
internal fun <K, V> Map<K, V>.frozen(): Map<K, V> =
    if (isEmpty()) emptyMap() else buildMap(size) { putAll(this@frozen) }

/** Refuses what is no number. And -0 becomes 0, because the two are equal, but their hashes are not. */
internal fun Float.checked(name: String): Float {
    require(!isNaN()) { "$name is not a number" }
    return this + 0f
}

/** Makes it a part of a whole, from 0 to 1. */
internal fun Float.part(name: String): Float = checked(name).coerceIn(0f, 1f)

/** An [id] for a log. An address is one too, and can have a token in it. Then a number tells it from others. */
internal fun printed(id: String): String =
    if (id.all { it.isLetterOrDigit() || it in " .-_" }) id else "#" + id.hashCode().toHexString()
