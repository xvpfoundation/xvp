package com.xvpfoundation.xvp

import kotlinx.coroutines.ExperimentalForInheritanceCoroutinesApi
import kotlinx.coroutines.flow.FlowCollector
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** What a [Newest] shows from some change on. Changes are counted. */
internal class Version<out T>(val number: Long, val value: T)

/**
 * A [StateFlow] that takes its values from several threads at once, and never goes back to an older one.
 *
 * A `MutableStateFlow` cannot do that. A collector may run inside of the thread that sets a value, so nobody can hold a
 * lock meanwhile. And without one, a slow thread puts its old value over a newer one.
 */
// The interface can get more members, which would then have bodies. All others who derive a StateFlow count on that, too.
@OptIn(ExperimentalForInheritanceCoroutinesApi::class)
internal class Newest<T>(first: T) : StateFlow<T> {

    // Versions are the same only as objects, so two equal values never pass for each other.
    private val versions = MutableStateFlow(Version(0, first))

    override val value: T
        get() = versions.value.value

    override val replayCache: List<T>
        get() = listOf(value)

    /** Shows [version], unless a newer one was there already. */
    fun show(version: Version<T>) {
        do {
            val shown = versions.value
            if (shown.number >= version.number) return
        } while (!versions.compareAndSet(shown, version))
    }

    override suspend fun collect(collector: FlowCollector<T>): Nothing {
        var last: Version<T>? = null
        versions.collect { version ->
            val isNew = last?.value != version.value || last == null
            last = version
            if (isNew) collector.emit(version.value)
        }
    }
}
