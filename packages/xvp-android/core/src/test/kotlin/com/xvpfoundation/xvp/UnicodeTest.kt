package com.xvpfoundation.xvp

import java.nio.charset.Charset
import java.util.Locale
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals

class UnicodeTest {

    private fun read(text: String, charset: String, language: String?): String =
        unicode(text.toByteArray(Charset.forName(charset)), language).decodeToString()

    @Test
    fun unicodeStaysUnicode() {
        val text = "Où est-il ? Где он?"
        for (charset in listOf("UTF-8", "UTF-16", "x-UTF-16LE-BOM")) { // the last two begin with a mark
            assertEquals(text, read(text, charset, language = "ru"), charset)
        }
        assertContentEquals(ByteArray(0), unicode(ByteArray(0), language = null))
    }

    @Test
    fun theLanguageTellsHowToReadAnOldFile() {
        val files =
            listOf(
                Triple("Où est-il ?", "windows-1252", "fr"),
                Triple("Žluťoučký kůň", "windows-1250", "cs"),
                Triple("Где он?", "windows-1251", "ru-RU"),
                Triple("Πού είναι;", "windows-1253", "el"),
                Triple("Şimdi neredesin?", "windows-1254", "tr"),
                Triple("איפה הוא", "windows-1255", "he"),
                Triple("أين هو؟", "windows-1256", "ar"),
                Triple("Kur jis? Ačiū", "windows-1257", "lt"),
                Triple("เขาอยู่ไหน", "TIS-620", "th"),
                Triple("彼はどこ", "Shift_JIS", "ja"),
                Triple("어디 있어", "EUC-KR", "ko"),
                Triple("他在哪里", "GB18030", "zh"),
                Triple("他在哪裡", "Big5", "zh-Hant"),
                Triple("他在哪裡", "Big5", "zh-HK"),
            )
        for ((text, charset, language) in files) {
            assertEquals(text, read(text, charset, language), language)
        }
    }

    @Test
    fun theViewerDecidesIfNobodySaysTheLanguage() {
        val before = Locale.getDefault()
        try {
            Locale.setDefault(Locale.forLanguageTag("uk-UA"))
            assertEquals("Де він?", read("Де він?", "windows-1251", language = null))
        } finally {
            Locale.setDefault(before)
        }
    }
}
