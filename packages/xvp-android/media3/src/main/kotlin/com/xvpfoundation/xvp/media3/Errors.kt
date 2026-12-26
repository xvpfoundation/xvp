@file:OptIn(UnstableApi::class)

package com.xvpfoundation.xvp.media3

import androidx.annotation.OptIn
import androidx.media3.common.PlaybackException
import androidx.media3.common.util.UnstableApi
import com.xvpfoundation.xvp.AccessProblem
import com.xvpfoundation.xvp.XvpException

/** For Media3, with this one as its cause. An app finds everything there that a code cannot say. */
internal fun XvpException.playbackException(): PlaybackException = PlaybackException(message, this, media3Code)

private val XvpException.media3Code: Int
    get() =
        when (this) {
            is XvpException.Network ->
                if (isTimeout) PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT
                else PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED
            is XvpException.Http -> PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS
            is XvpException.Blocked ->
                when (problem) {
                    AccessProblem.ClearText -> PlaybackException.ERROR_CODE_IO_CLEARTEXT_NOT_PERMITTED
                    AccessProblem.LocalNetwork,
                    AccessProblem.Permission -> PlaybackException.ERROR_CODE_IO_NO_PERMISSION
                    else -> PlaybackException.ERROR_CODE_IO_UNSPECIFIED
                }
            is XvpException.Unsupported ->
                // Without a name for what is missing, it is the file itself that nothing here can read.
                if (missing.isEmpty()) PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED
                else PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED
            is XvpException.Damaged -> PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED
            is XvpException.Output -> PlaybackException.ERROR_CODE_DECODING_FAILED
            is XvpException.Storage -> PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND
            is XvpException.NativeLibrary,
            is XvpException.Internal -> PlaybackException.ERROR_CODE_FAILED_RUNTIME_CHECK
            else -> PlaybackException.ERROR_CODE_UNSPECIFIED
        }
