package com.xvpfoundation.xvp.android

import android.content.Context
import android.content.Intent
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.SeekableTransitionState
import androidx.compose.animation.core.rememberTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retainRetainedValuesStoreRegistry
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer
import com.xvpfoundation.xvp.downloads.Downloads
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/**
 * Home, and the player on top of it.
 *
 * @param sent what another app wants to be played
 * @param newPlayer makes the player. Tests give one that is simulated
 */
@Composable
fun App(
    library: Library,
    downloads: Downloads,
    sent: Intent? = null,
    onOpened: () -> Unit = {},
    newPlayer: (Context) -> XvpPlayer,
) {
    // This is all the navigation there is: empty for home, else what the player plays. It is still there after the
    // process has ended, and the player remembers the place by itself.
    var playing by rememberSaveable { mutableStateOf(emptyList<Media>()) }
    val scope = rememberCoroutineScope()
    fun open(items: List<Media>) {
        scope.launch { playing = library.named(items) }
    }
    LaunchedEffect(sent) {
        val items = sent?.media().orEmpty()
        if (items.isNotEmpty()) open(items)
        if (sent != null) onOpened()
    }

    // While a finger comes from the edge, home already looks out from behind the player.
    var back by remember { mutableStateOf<Float?>(null) }
    val screen = remember { SeekableTransitionState(playing) }
    LaunchedEffect(playing) {
        snapshotFlow { back }
            .collectLatest { if (it == null) screen.animateTo(playing) else screen.seekTo(it / 2, emptyList()) }
    }
    PredictiveBackHandler(enabled = playing.isNotEmpty()) { gesture ->
        try {
            gesture.collect { back = it.progress }
            playing = emptyList()
        } finally {
            back = null // also when the finger has gone back
        }
    }

    if (playing.isNotEmpty()) DarkSystemBars() // from the first moment of the change on
    val saved = rememberSaveableStateHolder()
    val retained = retainRetainedValuesStoreRegistry()
    rememberTransition(screen).AnimatedContent(
        transitionSpec = { fadeIn() + scaleIn(initialScale = 0.9f) togetherWith fadeOut() + scaleOut(targetScale = 0.9f) },
        contentKey = { it.isEmpty() }, // another film comes into the same player
    ) { items ->
        if (items.isEmpty()) {
            saved.SaveableStateProvider("home") { // keeps its place
                retained.LocalRetainedValuesStoreProvider("home") { // and its pictures
                    HomeScreen(library, downloads, onOpen = ::open)
                }
            }
        } else {
            PlayerScreen(items, library, downloads, onClose = { playing = emptyList() }, newPlayer)
        }
    }
}
