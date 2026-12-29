package com.xvpfoundation.xvp

import java.text.Bidi
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

// Where subtitles go. `SubtitlePainter.kt` measures and draws them.

/**
 * The same place with a left and a right. A cue can name the start of its lines, and that is on the right if [text] is
 * Arabic or Hebrew.
 */
internal fun EngineCue.Place.toPlacement(text: String): CuePlacement {
    val isRightToLeft = !Bidi(text, Bidi.DIRECTION_DEFAULT_LEFT_TO_RIGHT).baseIsLeftToRight()
    val isHorizontal = direction == EngineCue.Direction.Horizontal
    fun mirrored(part: Double, isMirrored: Boolean) = (if (isRightToLeft && isMirrored) 1 - part else part).toFloat()
    return CuePlacement(
        x = x.toFloat(),
        y = y.toFloat(),
        anchorX = mirrored(anchorX, hasLogicalAnchor && isHorizontal),
        anchorY = mirrored(anchorY, hasLogicalAnchor && !isHorizontal),
        line = line,
        size = size?.toFloat(),
        alignment = mirrored(align, !isPhysical),
        direction =
            when (direction) {
                EngineCue.Direction.Horizontal -> CueDirection.Horizontal
                EngineCue.Direction.Left -> CueDirection.VerticalLeft
                EngineCue.Direction.Right -> CueDirection.VerticalRight
            },
        region = region,
    )
}

/** A rectangle in pixels, such as the box of a cue, or a part of the controls. */
internal data class CueBox(val left: Float, val top: Float, val width: Float, val height: Float) {
    val right: Float
        get() = left + width

    val bottom: Float
        get() = top + height

    val isEmpty: Boolean
        get() = width <= 0f || height <= 0f

    /** What lies in both. It is empty if there is nothing. */
    fun intersect(other: CueBox): CueBox {
        val left = max(left, other.left)
        val top = max(top, other.top)
        return CueBox(left, top, min(right, other.right) - left, min(bottom, other.bottom) - top)
    }

    /** How much of each other they cover, in square pixels. */
    fun overlap(other: CueBox): Float =
        depth(left, width, other.left, other.width) * depth(top, height, other.top, other.height)

    /**
     * This box inside of [area] and off all [occupied] ones, as near to its place as it can be. It goes to the next
     * free line. If there is none, it slides along its line. If there is no room at all, it covers as little as it can.
     *
     * These are the rules of `crates/xvp-core/src/captions/layout.rs`. They are here once more, because a preview and
     * the tests of an app show subtitles too, and cannot load Rust.
     */
    fun placed(area: CueBox, direction: CueDirection, occupied: List<CueBox>): CueBox {
        val lastLeft = max(area.right - width, area.left)
        val lastTop = max(area.bottom - height, area.top)
        val start = copy(left = left.coerceIn(area.left, lastLeft), top = top.coerceIn(area.top, lastTop))
        fun covered(box: CueBox) = occupied.fold(0f) { sum, other -> sum + box.overlap(other) }

        var best = start
        var least = covered(start)
        var distance = 0f
        var isBestAside = false

        fun tryAt(place: Float, isDown: Boolean, isAside: Boolean) {
            val box =
                if (isDown) start.copy(top = place.coerceIn(area.top, lastTop))
                else start.copy(left = place.coerceIn(area.left, lastLeft))
            val cost = covered(box)
            val way = abs(box.left - start.left) + abs(box.top - start.top) // one of the two is 0
            if (cost < least || cost == least && isAside == isBestAside && way < distance) {
                best = box
                least = cost
                distance = way
                isBestAside = isAside
            }
        }

        for (isAside in listOf(false, true)) {
            if (least == 0f) break
            // The next line is further down, but the next column is beside the last one.
            val isDown = (direction == CueDirection.Horizontal) != isAside
            // The nearest free place touches another box or an edge.
            for (other in occupied) {
                val before = if (isDown) other.top - height else other.left - width
                val after = if (isDown) other.bottom else other.right
                // If both are equally near, the text goes on in its own direction.
                tryAt(if (direction == CueDirection.VerticalLeft) before else after, isDown, isAside)
                tryAt(if (direction == CueDirection.VerticalLeft) after else before, isDown, isAside)
            }
            tryAt(if (isDown) area.top else area.left, isDown, isAside)
            tryAt(if (isDown) lastTop else lastLeft, isDown, isAside)
        }
        return best
    }
}

/**
 * How deep two spans reach into each other. Less than a thousandth is nothing: two lines that touch are measured one by
 * one, and must not change places because of a fraction of a pixel.
 */
private fun depth(start: Float, length: Float, otherStart: Float, otherLength: Float): Float {
    val depth = min(start + length, otherStart + otherLength) - max(start, otherStart)
    return if (depth <= min(length, otherLength) / 1024) 0f else depth
}

/** Cues that share one box, one below the other. */
internal class CueGroup(val cues: List<Cue>) {
    val isSecond: Boolean = cues.first().isSecond

    /** Null for the usual place at the bottom. */
    val placement: CuePlacement? = cues.first().placement

    val direction: CueDirection = placement?.direction ?: CueDirection.Horizontal

    /** Where this group may be, in the [visible] part of the video. */
    fun area(visible: CueBox): CueBox =
        if (placement == null) visible.copy(height = visible.height * (1 - FREE_BELOW)) else visible

    /**
     * Where the box of this group wants to be.
     *
     * @param width of the box, and [height] with it
     * @param line how high one line of text is, or how wide one column
     * @param picture where the whole video is, also what is cut off
     * @param visible the part of the video that one can see
     */
    fun box(width: Float, height: Float, line: Float, picture: CueBox, visible: CueBox): CueBox {
        if (placement == null) {
            return CueBox(visible.left + (visible.width - width) / 2, area(visible).bottom - height, width, height)
        }
        val free = CueBox(
            picture.left + placement.x * picture.width - placement.anchorX * width,
            picture.top + placement.y * picture.height - placement.anchorY * height,
            width,
            height,
        )
        val number = placement.line ?: return free
        // Lines are counted from the first or from the last one that can be seen.
        val steps = if (number < 0) number + 1 else number
        return when (direction) {
            CueDirection.Horizontal -> {
                val step = height / max(1, (height / line).roundToInt())
                free.copy(top = visible.top + placement.y * (visible.height - height) + steps * step)
            }
            CueDirection.VerticalLeft,
            CueDirection.VerticalRight -> {
                val step = width / max(1, (width / line).roundToInt())
                val way = if (direction == CueDirection.VerticalLeft) -steps else steps
                free.copy(left = visible.left + placement.x * (visible.width - width) + way * step)
            }
        }
    }

    companion object {
        /** How much of the height stays free below usual subtitles. */
        private const val FREE_BELOW = 0.08f

        /** The usual ones come first, because all others make room for them. */
        fun of(cues: List<Cue>): List<CueGroup> =
            cues
                .filter { it.text.isNotBlank() }
                // ASS events may each have their own rotation, fade and syllable positions.
                .groupBy { if (it.appearance != null) it else it.isSecond to it.placement?.place() }
                .values
                .map(::CueGroup)
                .sortedWith(compareBy({ it.placement != null }, { it.isSecond }))

        /** What cues of one box have in common. Each of them can have an alignment of its own. */
        private fun CuePlacement.place(): Any = region ?: listOf(x, y, anchorX, anchorY, line, size, direction)
    }
}
