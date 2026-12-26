package com.xvpfoundation.xvp

import android.content.Context
import kotlin.time.Duration

/**
 * Why something cannot be played. [PlayerState.error] has it, and [MediaInspector] throws it. More classes can come, so
 * a `when` needs an `else`.
 *
 * Its [message] is for you: always the same for the same [code], with what to do about it. For a viewer there is
 * [userMessage]. Neither names an address. A [cause] from the network can name the server.
 */
public abstract class XvpException
internal constructor(
    /** Names the problem, such as "http.404". It never changes, so count by it. */
    public val code: String,
    /** Whether [XvpPlayer.play] may help, for example because the network is back or the viewer has allowed it since. */
    public val canRetry: Boolean,
    message: String,
    cause: Throwable? = null,
) : Exception(message, cause) {

    /** What differs from case to case, such as the status or the decoder, for a log. No address and no token. */
    public open val attributes: Map<String, String>
        get() = emptyMap()

    /** A sentence for the viewer, in the language of the device. */
    public fun userMessage(context: Context): String =
        when (this) {
            is Network -> context.getString(if (isTimeout) R.string.xvp_error_timeout else R.string.xvp_error_network)
            is Http ->
                context.getString(
                    if (status == 404 || status == 410) R.string.xvp_error_gone else R.string.xvp_error_refused,
                    status.toString(), // Android would write a number in the digits of the language
                )
            is Blocked ->
                context.getString(
                    when (problem) {
                        AccessProblem.ClearText -> R.string.xvp_error_insecure
                        AccessProblem.LocalNetwork -> R.string.xvp_error_local_network
                        AccessProblem.Permission -> R.string.xvp_error_permission
                        else -> R.string.xvp_error_app
                    }
                )
            is Unsupported -> context.getString(R.string.xvp_error_unsupported)
            is Damaged -> context.getString(R.string.xvp_error_damaged)
            is Output -> context.getString(R.string.xvp_error_output)
            is Storage -> context.getString(R.string.xvp_error_missing)
            is Download ->
                context.getString(
                    when (problem) {
                        DownloadProblem.Live -> R.string.xvp_error_download_live
                        DownloadProblem.Space -> R.string.xvp_error_download_space
                        else -> R.string.xvp_error_download
                    }
                )
            is NativeLibrary -> context.getString(R.string.xvp_error_device)
            else -> context.getString(R.string.xvp_error_internal)
        }

    /** Its [code], [attributes] and [message]. The name of the class means nothing after R8. */
    override fun toString(): String {
        val parts = listOf(code) + attributes.map { (name, value) -> "$name=$value" }
        return "XvpException(${parts.joinToString()}): $message"
    }

    /** The server cannot be reached. The player has tried for a while before it says so. */
    public class Network(
        /** Whether there was a connection, and nothing arrived for too long. */
        public val isTimeout: Boolean = false,
        cause: Throwable? = null,
    ) :
        XvpException(
            code = if (isTimeout) "network.timeout" else "network.lost",
            canRetry = true,
            message = "The server does not answer. Check the connection, the address and the INTERNET permission.",
            cause = cause,
        )

    /** The server refused. */
    public class Http(
        /** What the server answered, such as 404. */
        public val status: Int,
        /** What was asked for. */
        public val purpose: RequestPurpose = RequestPurpose.Media,
        /** When to ask again, if the server says so. */
        @Transient // An app may put an exception into its saved state, and a Duration does not go there
        public val retryAfter: Duration? = null,
    ) :
        XvpException(
            code = "http.$status",
            canRetry = status == 408 || status == 429 || status >= 500,
            message = "The server refused the request. For 401 and 403 see MediaLoader.preparing.",
        ) {
        override val attributes: Map<String, String>
            get() = buildMap {
                put("status", status.toString())
                put("purpose", purpose.toString())
                retryAfter?.let { put("retryAfter", it.toString()) }
            }
    }

    /** The device or the app does not allow it. */
    public class Blocked(
        /** What does not allow it. */
        public val problem: AccessProblem,
        cause: Throwable? = null,
    ) :
        XvpException(
            code = "blocked.$problem",
            canRetry = problem == AccessProblem.LocalNetwork,
            message = "Android or the app does not allow this address. The code says why.",
            cause = cause,
        )

    /** Nothing on this device plays the format. */
    public class Unsupported(
        missing: List<String> = emptyList(),
        /** Whether the app lacks the artifact `xvp-android-ffmpeg`, and that would most likely play it. */
        public val playsWithFfmpeg: Boolean = false,
    ) :
        XvpException(
            code = "format.unsupported",
            canRetry = false,
            message = "Nothing here decodes this. If playsWithFfmpeg is true, add xvp-android-ffmpeg.",
        ) {
        /** What is missing, as MIME types. */
        public val missing: List<String> = missing.frozen()

        override val attributes: Map<String, String>
            get() = mapOf("missing" to missing.joinToString(), "playsWithFfmpeg" to playsWithFfmpeg.toString())
    }

    /** The media is broken. */
    public class Damaged(
        /** What is wrong and where, for whoever made the file. */
        public val detail: String = ""
    ) : XvpException(code = "media.damaged", canRetry = false, message = "The media is damaged. See detail.") {
        override val attributes: Map<String, String>
            get() = mapOf("detail" to detail)
    }

    /** Every decoder or sound device that could play it gave up. */
    public class Output(
        /** The name of the last one that was tried. */
        public val device: String,
        /** What it said, such as a number of Android. */
        public val detail: String = "",
    ) :
        XvpException(
            code = "output.failed",
            canRetry = true,
            message = "A decoder or the sound device failed. Report the device and its model.",
        ) {
        override val attributes: Map<String, String>
            get() = mapOf("device" to device, "detail" to detail)
    }

    /** A file on this device is gone, or it cannot be read. */
    public class Storage(cause: Throwable? = null) :
        XvpException(
            code = "storage.failed",
            canRetry = false,
            message = "The file is gone, or it cannot be read.",
            cause = cause,
        )

    /**
     * It plays, but `xvp-android-downloads` cannot keep it. Only a download has this problem.
     *
     * @property problem why it cannot be downloaded
     */
    public class Download(public val problem: DownloadProblem) :
        XvpException(
            code = "download.$problem",
            canRetry = problem == DownloadProblem.Space,
            message = "This cannot be downloaded. The code says why.",
        )

    /** The native part of XVP is not in the app, or not for this processor. */
    public class NativeLibrary(abis: List<String> = emptyList(), cause: Throwable? = null) :
        XvpException(
            code = "native.missing",
            canRetry = false,
            message = "libxvp_android.so is not in this app for this processor. Check ABI filters and splits.",
            cause = cause,
        ) {
        /** What the device can run, such as `armeabi-v7a`. */
        public val abis: List<String> = abis.frozen()

        override val attributes: Map<String, String>
            get() = mapOf("abis" to abis.joinToString())
    }

    /** A mistake in XVP. Please send us [XvpPlayer.report]. */
    public class Internal(
        /** What went wrong, for us. */
        public val detail: String = "",
        cause: Throwable? = null,
    ) :
        XvpException(
            code = "internal",
            canRetry = true,
            message = "XVP made a mistake. Please report it with XvpPlayer.report().",
            cause = cause,
        ) {
        override val attributes: Map<String, String>
            get() = mapOf("detail" to detail)
    }
}

/** Why an address is not allowed. More can come, so a `when` needs an `else`. */
@JvmInline
public value class AccessProblem private constructor(private val name: String) {

    override fun toString(): String = name

    public companion object {

        /** `http` without encryption, which the network security configuration of the app forbids. */
        public val ClearText: AccessProblem = AccessProblem("clear-text")

        /** Android 17 asks the viewer before an app may talk to the home network. The app has to ask. */
        public val LocalNetwork: AccessProblem = AccessProblem("local-network")

        /** The right to read a `content` address or a file is gone. */
        public val Permission: AccessProblem = AccessProblem("permission")

        /** The [MediaLoader] of the app threw. What it threw is the cause. */
        public val RefusedByApp: AccessProblem = AccessProblem("app")
    }
}

/** Why something cannot be downloaded. More can come, so a `when` needs an `else`. */
@JvmInline
public value class DownloadProblem private constructor(private val name: String) {

    override fun toString(): String = name

    public companion object {

        /** A live stream has no end. */
        public val Live: DownloadProblem = DownloadProblem("live")

        /** The stream needs a licence. */
        public val Licence: DownloadProblem = DownloadProblem("licence")

        /** The server does not say how long the film is, or gives out no parts of it. */
        public val Length: DownloadProblem = DownloadProblem("length")

        /** The device has no room for it. */
        public val Space: DownloadProblem = DownloadProblem("space")

        internal fun named(name: String) = DownloadProblem(name)
    }
}
