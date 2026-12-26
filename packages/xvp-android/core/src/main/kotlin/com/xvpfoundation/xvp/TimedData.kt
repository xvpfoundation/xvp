package com.xvpfoundation.xvp

/** The same as an event. Rust leaves the attributes as the playlist writes them. */
internal fun News.Range.toEvent(media: Media): PlayerEvent.TimedMetadata {
    val values =
        ATTRIBUTE.findAll(attributes).associate { it.groupValues[1] to it.groupValues[2].removeSurrounding("\"") }
    val splice = SPLICES.firstNotNullOfOrNull(values::get)
    return PlayerEvent.TimedMetadata(
        media = media,
        scheme = kind ?: if (splice != null) "urn:scte:scte35:2013:bin" else "EXT-X-DATERANGE",
        id = id,
        start = position,
        duration = duration,
        values = values,
        data = splice?.let(::bytes),
    )
}

/** The same as an event. */
internal fun News.Message.toEvent(media: Media): PlayerEvent.TimedMetadata =
    PlayerEvent.TimedMetadata(
        media = media,
        scheme = scheme,
        id = id.toString(),
        start = position,
        duration = duration,
        values = listOfNotNull(value?.let { "value" to it }, title?.let { "title" to it }).toMap(),
        data = data.takeIf { it.isNotEmpty() },
    )

/** Reads a number such as `0xFC30`. Null if it is none. */
private fun bytes(number: String): ByteArray? =
    try {
        number.lowercase().removePrefix("0x").hexToByteArray().takeIf { it.isNotEmpty() }
    } catch (_: IllegalArgumentException) {
        null
    }

/** A name and a value. In quotation marks, a value can have a comma. */
private val ATTRIBUTE = Regex("""([A-Z0-9-]+)=("[^"]*"|[^,]*)""")

/** Where a stream says that an ad begins or ends. */
private val SPLICES = listOf("SCTE35-OUT", "SCTE35-IN", "SCTE35-CMD")
