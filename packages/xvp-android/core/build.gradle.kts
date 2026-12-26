plugins { id("xvp.library") }

description = "Plays video and audio."

android {
    namespace = "com.xvpfoundation.xvp"
    resourcePrefix = "xvp_"
    defaultConfig { consumerProguardFiles("consumer-rules.pro") }
    testOptions.unitTests.isIncludeAndroidResources = true // for our texts in Robolectric
    sourceSets.getByName("test").resources.directories += "../../../crates/xvp-android/samples" // Rust reads them too
    sourceSets.getByName("androidTest").assets.directories += "../../../testdata" // no task fills it, so this is enough
    androidResources.noCompress += "avi" // the tests open it by its place in the package
    // -PxvpMinified runs the device tests after R8, with the rules that apps get.
    testBuildType = if (providers.gradleProperty("xvpMinified").isPresent) "release" else "debug"
    buildTypes { release { androidTest { enableMinification = true } } }
}

dependencies {
    api(libs.kotlinx.coroutines.core) // StateFlow is part of our API
    api(libs.androidx.annotation) // annotations only. Lint in the app needs them
    api(libs.androidx.compose.runtime.annotation)
    testImplementation(libs.kotlin.test.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.robolectric)
    androidTestImplementation(libs.kotlin.test.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.leakcanary.instrumentation)
    androidTestImplementation(libs.okhttp.mockwebserver)
}

val nativeLibraries =
    tasks.register<CargoLibraries>("nativeLibraries") {
        command = "android"
        sdk = androidComponents.sdkComponents.sdkDirectory
        ndkVersion = android.ndkVersion
    }

val versionInCode = tasks.register<WriteVersion>("versionInCode") { version = project.version.toString() }

androidComponents.onVariants { it.sources.kotlin?.addGeneratedSourceDirectory(versionInCode, WriteVersion::output) }

val testKey = tasks.register<WriteTestKey>("testKey")

androidComponents.onVariants { variant ->
    val sources = variant.androidTest?.sources ?: return@onVariants
    sources.assets?.addGeneratedSourceDirectory(testKey, WriteTestKey::assets)
    sources.res?.addGeneratedSourceDirectory(testKey, WriteTestKey::resources)
}

// AGP picks the folder, and runs the task when something needs the files. Whoever changes only Kotlin can bring finished
// libraries with -PxvpLibraries=/their/folder, and needs neither Rust nor the NDK.
val finished = providers.gradleProperty("xvpLibraries")

androidComponents.onVariants { variant ->
    val libraries = variant.sources.jniLibs
    if (finished.isPresent) {
        libraries?.addStaticSourceDirectory(finished.get())
    } else {
        libraries?.addGeneratedSourceDirectory(nativeLibraries, CargoLibraries::output)
    }
}
