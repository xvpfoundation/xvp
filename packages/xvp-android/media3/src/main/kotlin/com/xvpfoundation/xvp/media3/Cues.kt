@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import android.graphics.Bitmap
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Build
import android.text.Layout
import android.text.SpannableString
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.UnderlineSpan
import androidx.annotation.OptIn
import androidx.media3.common.text.Cue as Media3Cue
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.Cue
import com.xvpfoundation.xvp.CueDirection
import com.xvpfoundation.xvp.CuePlacement
import com.xvpfoundation.xvp.CueStyle
import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.visibleImages

@kotlin.OptIn(InternalXvpApi::class)
internal fun List<Cue>.cueGroup(): CueGroup {
    if (isEmpty()) return CueGroup.EMPTY_TIME_ZERO
    val video = RectF(0f, 0f, 1f, 1f)
    val images = visibleImages(video, video)
    return CueGroup(mapIndexed { at, cue -> cue.media3(images[at]) }, maxOf { it.start }.inWholeMicroseconds)
}

private fun Cue.media3(image: Pair<Bitmap, RectF>?): Media3Cue {
    val cue = Media3Cue.Builder()
    val placement = placement
    when {
        image != null -> {
            val (bitmap, place) = image
            cue.setBitmap(bitmap)
                .setPosition(place.left)
                .setPositionAnchor(Media3Cue.ANCHOR_TYPE_START)
                .setLine(place.top, Media3Cue.LINE_TYPE_FRACTION)
                .setLineAnchor(Media3Cue.ANCHOR_TYPE_START)
                .setSize(place.width())
                .setBitmapHeight(place.height())
        }
        else -> {
            cue.setText(styled())
            when {
                placement != null -> cue.place(placement)
                // The first language keeps the usual place at the bottom.
                isSecond -> cue.setLine(0f, Media3Cue.LINE_TYPE_NUMBER)
            }
        }
    }
    return cue.build()
}

private fun Cue.styled(): CharSequence {
    if (styles.isEmpty()) return text
    val styled = SpannableString(text)
    styles.forEach { style -> style.spans().forEach { styled.set(it, style.start, style.end) } }
    return styled
}

private fun SpannableString.set(span: Any, start: Int, end: Int) {
    val from = start.coerceIn(0, length)
    setSpan(span, from, end.coerceIn(from, length), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
}

private fun CueStyle.spans(): List<Any> = buildList {
    color?.let { add(ForegroundColorSpan(it)) }
    if (Build.VERSION.SDK_INT >= 28) typeface?.let { add(TypefaceSpan(it)) }
    if (isBold) add(StyleSpan(Typeface.BOLD))
    if (isItalic) add(StyleSpan(Typeface.ITALIC))
    if (isUnderlined) add(UnderlineSpan())
    if (isStruckThrough) add(StrikethroughSpan())
}

private fun Media3Cue.Builder.place(placement: CuePlacement) {
    val line = placement.line
    val isHorizontal = placement.direction == CueDirection.Horizontal
    // Media3 counts along the text and across it, and XVP from the left and from the top.
    val along = if (isHorizontal) placement.x else placement.y
    val alongAnchor = if (isHorizontal) placement.anchorX else placement.anchorY
    val across = if (isHorizontal) placement.y else placement.x
    val acrossAnchor = if (isHorizontal) placement.anchorY else placement.anchorX
    // Columns that go to the left are counted from the right.
    val isFromRight = placement.direction == CueDirection.VerticalLeft
    setPosition(along)
    setPositionAnchor(anchor(alongAnchor))
    if (line != null) {
        setLine(line.toFloat(), Media3Cue.LINE_TYPE_NUMBER)
    } else {
        setLine(if (isFromRight) 1 - across else across, Media3Cue.LINE_TYPE_FRACTION)
        setLineAnchor(anchor(if (isFromRight) 1 - acrossAnchor else acrossAnchor))
    }
    placement.size?.let(::setSize)
    setTextAlignment(
        when (anchor(placement.alignment)) {
            Media3Cue.ANCHOR_TYPE_START -> Layout.Alignment.ALIGN_NORMAL
            Media3Cue.ANCHOR_TYPE_END -> Layout.Alignment.ALIGN_OPPOSITE
            else -> Layout.Alignment.ALIGN_CENTER
        }
    )
    when (placement.direction) {
        CueDirection.Horizontal -> Unit
        CueDirection.VerticalLeft -> setVerticalType(Media3Cue.VERTICAL_TYPE_RL)
        CueDirection.VerticalRight -> setVerticalType(Media3Cue.VERTICAL_TYPE_LR)
    }
}

/** Media3 knows only three places in a box. */
private fun anchor(part: Float): Int =
    when {
        part < 0.25f -> Media3Cue.ANCHOR_TYPE_START
        part > 0.75f -> Media3Cue.ANCHOR_TYPE_END
        else -> Media3Cue.ANCHOR_TYPE_MIDDLE
    }
