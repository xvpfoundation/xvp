package com.xvpfoundation.xvp

import android.content.Context
import android.hardware.display.DisplayManager
import android.media.MediaCodecInfo
import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaCodecList
import android.os.Build
import android.view.Display
import java.util.Locale
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/** What Rust has to know about the device that it runs on, see [Native.decoders]. */
internal class DeviceInfo(
    /** The version of Android. */
    val level: Int,
    /** The company and the names of the model and the device. */
    val names: List<String>,
    /** An app hears of a refresh of the display so many nanoseconds after it. */
    val refreshOffset: Long,
    /** In the order of the device, which has its favorites first. */
    val decoders: List<Decoder>,
) {
    /** One kind of media that a decoder takes. */
    class Decoder(
        val name: String,
        val mimeType: String,
        val isSoftware: Boolean,
        /** Whether the size of the pictures can change while it runs. */
        val isAdaptive: Boolean,
        /** The largest pictures. */
        val width: Int,
        val height: Int,
        /** Each profile with its highest level. */
        val profiles: Map<Int, Int>,
    )

    fun encode(): ByteArray {
        val to = MessageWriter()
        to.int(level)
        names.forEach { to.text(it.lowercase(Locale.ROOT)) }
        to.long(refreshOffset)
        to.list(decoders) { decoder ->
            to.text(decoder.name)
            to.text(decoder.mimeType.lowercase(Locale.ROOT))
            to.flag(decoder.isSoftware)
            to.flag(decoder.isAdaptive)
            to.int(decoder.width)
            to.int(decoder.height)
            to.list(decoder.profiles.toList()) { (profile, level) ->
                to.int(profile)
                to.int(level)
            }
        }
        return to.toByteArray()
    }

    companion object {
        /** Asks the device. That takes a while, so do it once and not on the main thread. */
        fun of(context: Context): DeviceInfo {
            val display = context.getSystemService(DisplayManager::class.java)?.getDisplay(Display.DEFAULT_DISPLAY)
            val codecs = codecs().filterNot { it.isEncoder }
            return DeviceInfo(
                level = Build.VERSION.SDK_INT,
                names = listOf(Build.MANUFACTURER, Build.MODEL, Build.DEVICE),
                refreshOffset = display?.appVsyncOffsetNanos ?: 0,
                decoders = codecs.filterNot { it.isOtherName }.flatMap { it.kinds() },
            )
        }

        private fun codecs(): List<MediaCodecInfo> =
            try {
                MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.asList()
            } catch (error: RuntimeException) {
                // Rust has decoders of its own for some media, and waits for this answer.
                logError("Android does not know its decoders", error)
                emptyList()
            }

        /** Some decoders are there twice, so that apps find them by their old name. */
        private val MediaCodecInfo.isOtherName: Boolean
            get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && isAlias

        private fun MediaCodecInfo.kinds(): List<Decoder> = supportedTypes.mapNotNull { type ->
            val abilities = abilities(type) ?: return@mapNotNull null
            // These show nothing without a key or without sound of their own.
            val needsMore =
                abilities.isFeatureRequired(CodecCapabilities.FEATURE_SecurePlayback) ||
                    abilities.isFeatureRequired(CodecCapabilities.FEATURE_TunneledPlayback)
            if (needsMore) return@mapNotNull null
            val video = abilities.videoCapabilities
            Decoder(
                name = name,
                mimeType = type,
                isSoftware = isSoftware(name, type),
                isAdaptive = abilities.isFeatureSupported(CodecCapabilities.FEATURE_AdaptivePlayback),
                width = video?.supportedWidths?.upper ?: 0,
                height = video?.supportedHeights?.upper ?: 0,
                profiles = abilities.profileLevels.groupingBy { it.profile }.fold(0) { most, it -> maxOf(most, it.level) },
            )
        }

        /** Asks twice, because Android throws while its media server starts again. */
        private fun MediaCodecInfo.abilities(type: String): CodecCapabilities? {
            repeat(2) {
                try {
                    return getCapabilitiesForType(type)
                } catch (error: IllegalArgumentException) {
                    logDebug("$name does not say how it decodes $type", error)
                }
            }
            return null
        }

        /** Whether it runs on the processor and not on a chip for this. */
        private fun MediaCodecInfo.isSoftware(name: String, type: String): Boolean {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) return isSoftwareOnly
            // Before Android 10 only the names tell.
            val lower = name.lowercase(Locale.ROOT)
            return when {
                type.startsWith("audio/") -> true
                lower.startsWith("arc.") -> false
                lower == "omx.qcom.video.decoder.hevcswvdec" -> true
                lower.startsWith("omx.sec.") -> ".sw." in lower
                SOFTWARE.any(lower::startsWith) -> true
                else -> !lower.startsWith("omx.") && !lower.startsWith("c2.")
            }
        }

        private val SOFTWARE = listOf("omx.google.", "omx.ffmpeg.", "c2.android.", "c2.google.")
    }
}

/** Tells Rust once in each process what this device decodes. That takes a while, so nobody waits for it here. */
internal object Decoders {
    private val isAnnounced = AtomicBoolean()

    fun announce(context: Context) {
        if (!isAnnounced.compareAndSet(false, true)) return
        val _ = thread(name = "xvp.decoders") {
            val message = DeviceInfo.of(context).encode()
            check(Native.decoders(message, message.size)) { "Rust does not understand what this device decodes" }
        }
    }
}
