package com.xvpfoundation.xvp.downloads

import com.xvpfoundation.xvp.InternalXvpApi
import com.xvpfoundation.xvp.LogLevel
import com.xvpfoundation.xvp.Xvp

@OptIn(InternalXvpApi::class)
internal fun logWarning(message: String, cause: Throwable? = null): Unit = Xvp.log(LogLevel.Warning, message, cause)
