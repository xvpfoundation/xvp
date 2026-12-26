package com.xvpfoundation.xvp.android

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.MediaInspector
import com.xvpfoundation.xvp.XvpException
import com.xvpfoundation.xvp.downloads.DownloadStatus
import com.xvpfoundation.xvp.downloads.Downloads
import com.xvpfoundation.xvp.ui.formatPlaybackTime

/** Open a file or an address, go on with something from before, or try the film that is in the app. */
@Composable
fun HomeScreen(library: Library, downloads: Downloads, onOpen: (List<Media>) -> Unit) {
    val context = LocalContext.current
    val entries by library.entries.collectAsStateWithLifecycle()
    val kept by downloads.items.collectAsStateWithLifecycle()
    val samples = remember(context) { context.samples() }
    var asksForAddress by rememberSaveable { mutableStateOf(false) }
    val pickFile = rememberFilePicker(FilmTypes) { onOpen(listOf(Media(it.toString()))) }

    val margin = if (isTv()) 48.dp else 24.dp // a TV may cut off its edges
    LazyVerticalGrid(
        columns = GridCells.Adaptive(minSize = 260.dp), // one on a phone, two on an open foldable, four on a tablet
        modifier = Modifier.fillMaxSize().background(LocalPalette.current.canvas),
        contentPadding = WindowInsets.safeDrawing.add(WindowInsets(margin, 24.dp, margin, 24.dp)).asPaddingValues(),
        horizontalArrangement = Arrangement.spacedBy(20.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        line {
            // The buttons stay together, so on a phone they go below the logo.
            FlowRow(
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalArrangement = Arrangement.spacedBy(20.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Image(painterResource(R.drawable.xvp_logo), "XVP", Modifier.padding(end = 24.dp).height(28.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Button(stringResource(R.string.open_file), pickFile, R.drawable.file, isMain = true)
                    Button(stringResource(R.string.open_address), { asksForAddress = true }, R.drawable.link)
                }
            }
        }
        if (entries.isNotEmpty()) line { Headline(stringResource(R.string.go_on)) }
        itemsIndexed(entries, key = { _, entry -> entry.media.id }) { at, entry ->
            val modifier = if (at == 0) Modifier.takesFocusOnTv() else Modifier // it is what the viewer comes back from
            Card(entry, modifier.animateItem(), onRemove = { library.remove(entry) }) { onOpen(listOf(entry.media)) }
        }
        if (kept.isNotEmpty()) line { Headline(stringResource(R.string.downloads)) }
        items(kept, key = { "download ${it.media.id}" }) {
            val entry = Library.Entry(it.media)
            val fraction = it.fraction.takeIf { _ -> it.status != DownloadStatus.Done }
            Card(entry, Modifier.animateItem(), it.about(context), fraction, { downloads.remove(it.media.id) }) {
                onOpen(listOf(it.media))
            }
        }
        line { Headline(stringResource(R.string.try_it)) }
        itemsIndexed(samples, key = { _, media -> "sample ${media.id}" }) { at, media ->
            val modifier = if (at == 0 && entries.isEmpty()) Modifier.takesFocusOnTv() else Modifier
            Card(Library.Entry(media), modifier) { onOpen(listOf(media)) }
        }
    }
    if (asksForAddress) {
        AddressDialog(onDismiss = { asksForAddress = false }) {
            asksForAddress = false
            onOpen(listOf(Media(it)))
        }
    }
}

/** Something as wide as the grid. */
private fun LazyGridScope.line(content: @Composable () -> Unit) =
    item(span = { GridItemSpan(maxLineSpan) }) { content() }

@Composable
private fun Headline(text: String) = Text(text, Modifier.semantics { heading() }, Type.Title)

@Composable
private fun Card(
    entry: Library.Entry,
    modifier: Modifier = Modifier,
    about: String? = null,
    fraction: Float? = entry.fraction,
    onRemove: (() -> Unit)? = null,
    onClick: () -> Unit,
) {
    val palette = LocalPalette.current
    val media = entry.media
    val server = media.uri.toUri().takeIf { it.isWeb }?.host
    Column(
        modifier
            .clip(Rounded)
            .combinedClickable(
                onLongClickLabel = onRemove?.let { stringResource(R.string.remove) },
                onLongClick = onRemove,
                onClick = onClick,
            )
            .background(palette.panel)
    ) {
        Box(Modifier.fillMaxWidth().aspectRatio(16 / 9f).background(palette.onFill), Alignment.Center) {
            val picture = pictureOf(entry)
            if (picture == null) {
                Icon(if (server == null) R.drawable.file else R.drawable.link, null, color = palette.fill, size = 32.dp)
            } else {
                Image(picture.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            }
            if (fraction != null) {
                Box(
                    Modifier.align(Alignment.BottomStart)
                        .fillMaxWidth()
                        .height(4.dp)
                        .semantics { progressBarRangeInfo = ProgressBarRangeInfo(fraction, 0f..1f) }
                        .drawBehind {
                            drawRect(Color.White, alpha = 0.3f)
                            drawRect(Mint, size = size.copy(width = size.width * fraction))
                        }
                )
            }
        }
        Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), Arrangement.spacedBy(2.dp)) {
            val place = media.artist ?: server ?: entry.duration?.let { formatPlaybackTime(LocalContext.current, it) }
            Text(entry.name ?: media.name, style = Type.Label)
            Text(about ?: place.orEmpty(), style = Type.Small, color = palette.quiet)
        }
    }
}

/** A picture of the place where the viewer stopped, or of one with light. Only of files, because a server costs time. */
@Composable
private fun pictureOf(entry: Library.Entry): Bitmap? {
    val context = LocalContext.current
    // Whoever comes home again sees them at once.
    var picture by retain(entry.media.id) { mutableStateOf<Bitmap?>(null) }
    var pictured by retain(entry.media.id) { mutableStateOf<Library.Entry?>(null) }
    LaunchedEffect(entry) {
        if (pictured == entry || entry.media.uri.toUri().isWeb) return@LaunchedEffect
        picture =
            try {
                MediaInspector(context).thumbnail(entry.media, entry.position)
            } catch (_: XvpException) {
                null // the player says what is wrong, once somebody opens it
            }
        pictured = entry
    }
    return picture
}
