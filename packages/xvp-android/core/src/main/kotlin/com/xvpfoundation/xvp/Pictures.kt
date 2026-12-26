package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapRegionDecoder
import android.graphics.Rect
import java.io.IOException
import java.nio.ByteBuffer
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** Decodes a picture in a file, made smaller if one of its sides is longer than [size]. Null if Android cannot read it. */
internal fun decodePicture(file: ByteArray, size: Int = 1024): Bitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(file, 0, file.size, options)
    val longer = maxOf(options.outWidth, options.outHeight)
    if (longer <= 0) return null
    options.inJustDecodeBounds = false
    if (longer > size) {
        // The first step costs no memory for the large picture, and the second one hits the size.
        options.inSampleSize = (longer / size).takeHighestOneBit()
        options.inDensity = longer
        options.inTargetDensity = size * options.inSampleSize
    }
    return BitmapFactory.decodeByteArray(file, 0, file.size, options)?.apply { density = Bitmap.DENSITY_NONE }
}

/** Cuts pictures for the timeline out of a sheet with many of them. Whoever drags along sees one after the other. */
internal class Sheets {
    private val turn = Mutex()
    private var file: ByteArray? = null
    private var sheet: BitmapRegionDecoder? = null

    /** Null if Android cannot read the sheet. */
    suspend fun cut(cell: News.Preview.Cell): Bitmap? = turn.withLock {
        if (!cell.image.contentEquals(file)) {
            sheet?.recycle()
            sheet = open(cell.image)
            file = cell.image
        }
        val sheet = sheet ?: return null
        val (width, height) = sheet.width / cell.columns to sheet.height / cell.rows
        val place = Rect(0, 0, width, height).apply { offset(cell.column * width, cell.row * height) }
        sheet.decodeRegion(place, null)
    }

    /** Gives the memory back. */
    suspend fun clear(): Unit = turn.withLock {
        sheet?.recycle()
        sheet = null
        file = null
    }

    private fun open(file: ByteArray): BitmapRegionDecoder? =
        try {
            @Suppress("DEPRECATION") // the new one came with Android 12
            BitmapRegionDecoder.newInstance(file, 0, file.size, false)
        } catch (error: IOException) {
            logWarning("Nobody can read the pictures for the timeline", error)
            null
        }
}

internal fun News.Preview.Pixels.toBitmap(): Bitmap =
    Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).apply { copyPixelsFromBuffer(ByteBuffer.wrap(pixels)) }
