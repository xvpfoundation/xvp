package com.xvpfoundation.xvp

import android.content.ContentProvider
import android.content.ContentValues
import android.content.res.AssetFileDescriptor
import android.database.Cursor
import android.net.Uri
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import com.xvpfoundation.xvp.test.R
import java.io.FileNotFoundException
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Shares a clip in all the ways of other apps. The path says how. */
class ClipProvider : ContentProvider() {

    override fun onCreate() = true

    override fun openTypedAssetFile(uri: Uri, type: String, options: Bundle?, signal: CancellationSignal?): AssetFileDescriptor {
        val resources = checkNotNull(context).resources
        return when (uri.lastPathSegment) {
            // A part of a larger file, which the package of the app is.
            "file" -> resources.openRawResourceFd(R.raw.small)
            // Bytes that come one after the other, as from the cloud.
            "pipe" -> {
                val (from, to) = ParcelFileDescriptor.createPipe()
                val _ = thread {
                    try {
                        ParcelFileDescriptor.AutoCloseOutputStream(to).use { out ->
                            resources.openRawResource(R.raw.small).use { it.copyTo(out) }
                        }
                    } catch (_: IOException) {
                        // Nobody reads any more.
                    }
                }
                AssetFileDescriptor(from, 0, AssetFileDescriptor.UNKNOWN_LENGTH)
            }
            // It has to be loaded first, and that takes for ever.
            "slow" -> {
                val isOver = CountDownLatch(1)
                checkNotNull(signal).setOnCancelListener(isOver::countDown)
                hasBegun.countDown()
                check(isOver.await(20, TimeUnit.SECONDS)) { "Nobody has cancelled this" }
                wasCancelled.countDown()
                throw FileNotFoundException("It was cancelled")
            }
            "secret" -> throw SecurityException("Ask the viewer first")
            "broken" -> error("This app has a mistake")
            else -> throw FileNotFoundException("Nothing is there")
        }
    }

    override fun getType(uri: Uri): String = "video/mp4"

    override fun query(uri: Uri, columns: Array<String>?, where: String?, values: Array<String>?, order: String?): Cursor? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, where: String?, values: Array<String>?): Int = 0

    override fun update(uri: Uri, content: ContentValues?, where: String?, values: Array<String>?): Int = 0

    companion object {
        const val ADDRESS = "content://com.xvpfoundation.xvp.test.clips"

        var hasBegun = CountDownLatch(1)
        var wasCancelled = CountDownLatch(1)
    }
}
