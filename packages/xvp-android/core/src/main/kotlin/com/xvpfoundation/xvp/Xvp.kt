@file:OptIn(InternalXvpApi::class)

package com.xvpfoundation.xvp

import android.content.Context
import android.util.Log
import kotlinx.coroutines.asExecutor

/** What belongs to no single player. */
public object Xvp {

    /** The version of the SDK that is in the app, such as "1.2.0". */
    public val version: String
        get() = VERSION

    @Volatile
    internal var logger: XvpLogger = XvpLogger { level, message, cause ->
        try {
            when (level) {
                LogLevel.Debug -> Unit
                LogLevel.Warning -> Log.w(TAG, message, cause)
                LogLevel.Error -> Log.e(TAG, message, cause)
            }
        } catch (_: RuntimeException) {
            // The test of an app on the JVM, where all of Android throws. A warning must not end it.
            println("$TAG $level: $message")
        }
    }
        private set

    /**
     * Whether the artifact `xvp-android-ffmpeg` is in the app and fits. If it is there and does not fit, the log says
     * why.
     *
     * Players find it without this, once nothing else can play something. The first call loads it, like the first call
     * of [System.loadLibrary].
     */
    public val hasFfmpeg: Boolean
        get() = Native.failure == null && Native.hasFfmpeg()

    /**
     * Prepares the first video of the app, for when you know that one comes soon: loads the native library, asks the device
     * for its decoders and starts the network. Without this, all of that happens when the first item is opened.
     *
     * It returns at once, and does nothing that was done before. It costs memory and some threads that stay, so call it
     * when a page with a video opens, and not when the app starts.
     *
     * @param loader the one that your players get. One that you have written yourself is left alone
     */
    public fun warmUp(context: Context, loader: MediaLoader = MediaLoader.System) {
        val app = context.applicationContext
        SystemLoader.start(app)
        loader.system?.getReady()
        WebLoader.DISPATCHER.asExecutor().execute { if (Native.failure == null) Decoders.announce(app) }
    }

    /** Where the log goes. Until you call this, warnings and errors go to logcat. */
    public fun setLogger(logger: XvpLogger) {
        this.logger = logger
    }

    /** For what the other artifacts have to say. */
    @InternalXvpApi
    public fun log(level: LogLevel, message: String, cause: Throwable?) {
        logger.log(level, message, cause)
    }

    private const val TAG = "XVP"
}

/** Takes lines of the log, from any thread. They hold no address, header or token. */
public fun interface XvpLogger {
    /** Takes one line. The [cause] is null if nothing was thrown. */
    public fun log(level: LogLevel, message: String, cause: Throwable?)
}

/** How much a line of the log matters. */
public enum class LogLevel {
    /** A detail that helps to find a mistake. Without a logger of your own nobody gets it. */
    Debug,
    /** Something did not work, or the app uses the SDK in a wrong way. */
    Warning,
    /** Something that should never happen, such as a mistake in XVP or an exception of `onEvent`. */
    Error,
}

internal fun logDebug(message: String, cause: Throwable? = null): Unit = Xvp.log(LogLevel.Debug, message, cause)

internal fun logWarning(message: String, cause: Throwable? = null): Unit = Xvp.log(LogLevel.Warning, message, cause)

internal fun logError(message: String, cause: Throwable? = null): Unit = Xvp.log(LogLevel.Error, message, cause)

/** Easy to get wrong. Read the documentation first. */
@RequiresOptIn("Read the documentation before you use this.", RequiresOptIn.Level.WARNING)
@Retention(AnnotationRetention.BINARY)
public annotation class DelicateXvpApi

/** For the artifacts of XVP only. It can change or go at any time. */
@RequiresOptIn("This belongs to XVP itself.", RequiresOptIn.Level.ERROR)
@Retention(AnnotationRetention.BINARY)
public annotation class InternalXvpApi
