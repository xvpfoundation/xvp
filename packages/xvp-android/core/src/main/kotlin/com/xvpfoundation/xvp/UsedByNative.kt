package com.xvpfoundation.xvp

/** Rust calls this by its name. `consumer-rules.pro` keeps it in an app that R8 has made smaller. */
@Retention(AnnotationRetention.BINARY)
@Target(AnnotationTarget.FUNCTION)
internal annotation class UsedByNative
