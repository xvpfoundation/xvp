package com.xvpfoundation.xvp

import android.content.ContextWrapper
import android.content.res.Configuration
import android.os.LocaleList
import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@OptIn(InternalXvpApi::class)
@RunWith(RobolectricTestRunner::class)
class DownloadPlanTest {

    @Test
    fun headersOnlyGoToTheServerOfTheMedia() {
        val media = Media("https://example.com/a.m3u8", id = "a", headers = mapOf("Cookie" to "1"))
        fun request(uri: String) = DownloadStep.Load("a", uri, 0L..9, RequestPurpose.Media, isFile = true).request(media)
        assertEquals(mapOf("Cookie" to "1"), request("https://example.com/1.ts").headers)
        assertEquals(emptyMap(), request("https://example.org/1.ts").headers)
        assertEquals("a", request("https://example.com/1.ts").mediaId)
    }

    /** One with commas is a ranking, so only one of them comes. */
    @Test
    fun withoutAWishTheViewerHearsTheirLanguage() {
        val context = RuntimeEnvironment.getApplication()
        val languages = Configuration().apply { setLocales(LocaleList.forLanguageTags("de-AT,fr")) }
        val viewer =
            object : ContextWrapper(context) {
                override fun getApplicationContext() = context.createConfigurationContext(languages)
            }
        assertEquals(listOf("de-AT,fr"), viewer.soundLanguages(emptyList()))
        assertEquals(listOf("en", "fr"), viewer.soundLanguages(listOf("en", "fr")))
    }
}
