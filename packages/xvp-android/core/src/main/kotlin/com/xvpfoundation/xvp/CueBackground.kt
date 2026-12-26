package com.xvpfoundation.xvp

import android.graphics.Path
import android.graphics.PointF
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/** What lies behind one line of text. */
internal class Strip(val left: Float, val right: Float, val top: Float, val bottom: Float)

/**
 * One shape around lines that touch each other, with round corners on the outside and on the inside. With a shape for
 * each line one would see where two of them meet, because the color lets the picture through.
 */
internal fun backgroundOf(strips: List<Strip>, corner: Float): Path {
    val path = Path()
    var rest = strips
    while (rest.isNotEmpty()) {
        val block = rest.takeWhile { it.right > it.left } // an empty line has nothing behind it
        if (block.isNotEmpty()) path.add(block, corner)
        rest = rest.drop(block.size + 1)
    }
    return path
}

private fun Path.add(block: List<Strip>, corner: Float) {
    val left = evened(block.map { it.left }, corner, ::min)
    val right = evened(block.map { it.right }, corner, ::max)
    val down = block.flatMapIndexed { at, it -> listOf(PointF(right[at], it.top), PointF(right[at], it.bottom)) }
    val up = block.flatMapIndexed { index, it -> listOf(PointF(left[index], it.top), PointF(left[index], it.bottom)) }
    val points = down + up.asReversed()
    val corners = points.filterIndexed { index, point -> point != points[(index + 1) % points.size] }
    corners.forEachIndexed { index, point ->
        val start = point.towards(corners[(index + corners.size - 1) % corners.size], corner)
        if (index == 0) moveTo(start.x, start.y) else lineTo(start.x, start.y)
        val end = point.towards(corners[(index + 1) % corners.size], corner)
        quadTo(point.x, point.y, end.x, end.y)
    }
    close()
}

/** Makes edges the same that nearly are. A step that is smaller than its corners looks like a mistake. */
private fun evened(edges: List<Float>, corner: Float, outer: (Float, Float) -> Float): List<Float> {
    val result = edges.toMutableList()
    fun compare(index: Int, other: Int) {
        if (abs(result[index] - result[other]) < 2 * corner) result[index] = outer(result[index], result[other])
    }
    for (index in 1..result.lastIndex) compare(index, index - 1)
    for (index in result.lastIndex - 1 downTo 0) compare(index, index + 1)
    return result
}

/** The point where a corner at this one begins: at most half of the way to [next], or two of them would meet. */
private fun PointF.towards(next: PointF, corner: Float): PointF {
    val way = abs(next.x - x) + abs(next.y - y) // one of the two is 0
    val part = min(corner, way / 2) / way
    return PointF(x + (next.x - x) * part, y + (next.y - y) * part)
}
