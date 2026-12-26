@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp.ui

import android.view.TextureView
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.VideoSurfaceView
import com.xvpfoundation.xvp.VideoTextureView
import com.xvpfoundation.xvp.XvpPlayer
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class VideoSurfaceTest {
    @get:Rule internal val stage = Stage()
    private val rule = stage.rule

    private val surfaces
        get() = rule.runOnIdle { stage.views.filterIsInstance<VideoSurfaceView>().toList() }

    private fun film(): XvpPlayer = stage.simulation().player.also { it.open(Films.river) }

    @Test
    fun itShowsThePicturesAndLetsGoOfThePlayer() {
        val player = film()
        var isThere by mutableStateOf(true)
        stage.show { if (isThere) VideoSurface(player, Modifier.fillMaxWidth()) }
        stage.wait(1.seconds)
        val view = surfaces.single()
        assertSame(player, view.place.player)
        assertFalse(view.place.hasPicture.value)
        stage.makeSurfaces()
        stage.wait(1.seconds)
        assertTrue(view.place.hasPicture.value)
        isThere = false
        rule.waitForIdle()
        assertNull(view.place.player)
        assertFalse(view.place.hasPicture.value)
    }

    @Test
    fun theNewestPlaceHasThePicturesAndGivesThemBack() {
        val player = film()
        var hasSecond by mutableStateOf(false)
        stage.show {
            Column {
                VideoSurface(player, Modifier.fillMaxWidth())
                if (hasSecond) VideoSurface(player, Modifier.fillMaxWidth())
            }
        }
        stage.makeSurfaces()
        stage.wait(1.seconds)
        assertEquals(listOf(true), surfaces.map { it.place.hasPicture.value })
        hasSecond = true
        stage.wait(1.seconds)
        assertEquals(listOf(true, false), surfaces.map { it.place.hasPicture.value }.sortedDescending())
        stage.makeSurfaces()
        stage.wait(1.seconds)
        // The first one keeps its last picture.
        assertEquals(listOf(true, true), surfaces.map { it.place.hasPicture.value })
        hasSecond = false
        stage.wait(1.seconds)
        assertEquals(listOf(true), surfaces.map { it.place.hasPicture.value })
    }

    @Test
    fun aListUsesItsSurfacesAgain() {
        val players = List(60) { film() }
        val list = LazyListState()
        val seen = mutableSetOf<VideoSurfaceView>()
        stage.show(Stage.Device.Phone) {
            LazyColumn(Modifier.fillMaxSize(), list) {
                items(players.size) { VideoPlayer(players[it], Modifier.fillMaxWidth(), controls = {}) }
            }
        }
        for (row in 0..<56) {
            rule.runOnUiThread { list.requestScrollToItem(row) }
            rule.waitForIdle()
            seen += surfaces
            // Those that wait for the next row hold no player, or its decoder would stay open.
            val shown = list.layoutInfo.visibleItemsInfo.map { players[it.index] }
            val held = surfaces.filter { it.isAttachedToWindow }.mapNotNull { it.place.player }
            assertTrue(held.containsAll(shown), "row $row")
            assertTrue(held.size <= shown.size + 2, "row $row: ${held.size}")
        }
        assertTrue(seen.size <= 10, "${seen.size} surfaces")
    }

    @Test
    fun aTextureIsThereForEffects() {
        val player = film()
        stage.show { Box { VideoTexture(player, Modifier.fillMaxWidth()) } }
        stage.wait(1.seconds)
        val view = rule.runOnIdle { stage.views.filterIsInstance<TextureView>().single() }
        assertSame(player, (view as VideoTextureView).place.player)
        assertTrue(surfaces.isEmpty())
    }
}
