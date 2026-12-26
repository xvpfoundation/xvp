package com.xvpfoundation.xvp

import java.nio.charset.Charset
import java.util.Locale

/**
 * Turns a file with text into UTF-8, which is what Rust reads. Many files are older. They have the letters of one part of
 * the world only, and do not say of which.
 *
 * @param language what the app says about them. Null for the language of the viewer
 */
internal fun unicode(file: ByteArray, language: String?): ByteArray {
    if (file.isUtf8) return file
    // The mark of UTF-16, in both orders. Java reads and removes it.
    val mark = file.take(2).map { it.toInt() and 0xff }
    val charset =
        if (mark == listOf(0xff, 0xfe) || mark == listOf(0xfe, 0xff)) {
            Charsets.UTF_16
        } else {
            Charset.forName(codePage(language?.let(Locale::forLanguageTag) ?: Locale.getDefault()))
        }
    return file.toString(charset).encodeToByteArray()
}

private val ByteArray.isUtf8: Boolean
    get() =
        try {
            val _ = decodeToString(throwOnInvalidSequence = true)
            true
        } catch (_: CharacterCodingException) {
            false
        }

/** What Windows wrote in a country before it knew Unicode. */
private fun codePage(locale: Locale): String =
    when (locale.language) {
        "cs", "sk", "pl", "hu", "ro", "sl", "hr", "bs", "sq" -> "windows-1250"
        "ru", "uk", "be", "bg", "mk", "sr" -> "windows-1251"
        "el" -> "windows-1253"
        "tr", "az" -> "windows-1254"
        "he", "iw" -> "windows-1255" // Java has an older name for it as well
        "ar", "fa", "ur" -> "windows-1256"
        "et", "lv", "lt" -> "windows-1257"
        "vi" -> "windows-1258"
        "th" -> "TIS-620"
        "ja" -> "Shift_JIS"
        "ko" -> "EUC-KR"
        "zh" -> if (locale.script == "Hant" || locale.country in setOf("TW", "HK", "MO")) "Big5" else "GB18030"
        else -> "windows-1252"
    }
