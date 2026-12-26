package com.xvpfoundation.xvp

import android.os.Parcel
import android.os.Parcelable
import kotlin.time.Duration
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds

// How the public values go into a parcel. By hand, because the plugin for that would put its creators into the public
// API. Only the same release reads the bytes, so nothing in them says what they are.

/** Android looks for one with the name `CREATOR` in each class. */
internal inline fun <reified T : Any> creator(crossinline read: Parcel.() -> T): Parcelable.Creator<T> =
    object : Parcelable.Creator<T> {
        override fun createFromParcel(source: Parcel): T = source.read()

        override fun newArray(size: Int): Array<T?> = arrayOfNulls(size)
    }

internal inline fun <T : Any> Parcel.writeMaybe(value: T?, write: (T) -> Unit) {
    writeFlag(value != null)
    if (value != null) write(value)
}

internal inline fun <T : Any> Parcel.readMaybe(read: () -> T): T? = if (readFlag()) read() else null

internal fun Parcel.writeFlag(flag: Boolean): Unit = writeInt(if (flag) 1 else 0)

internal fun Parcel.readFlag(): Boolean = readInt() != 0

/** Text that is always there. */
internal fun Parcel.readText(): String = readString().orEmpty()

/** In two parts, because one number of nanoseconds ends after 292 years, and "forever" does not. */
internal fun Parcel.writeTime(time: Duration): Unit = time.toComponents { seconds, nanoseconds ->
    writeLong(seconds)
    writeInt(nanoseconds)
}

internal fun Parcel.readTime(): Duration = readLong().seconds + readInt().nanoseconds

internal fun Parcel.readTexts(): List<String> = createStringArrayList().orEmpty()

internal fun <T : Parcelable> Parcel.readValues(creator: Parcelable.Creator<T>): List<T> =
    createTypedArrayList(creator).orEmpty()

internal fun Parcel.writePairs(pairs: Map<String, String>) {
    writeInt(pairs.size)
    for ((name, value) in pairs) {
        writeString(name)
        writeString(value)
    }
}

internal fun Parcel.readPairs(): Map<String, String> = buildMap { repeat(readInt()) { put(readText(), readText()) } }
