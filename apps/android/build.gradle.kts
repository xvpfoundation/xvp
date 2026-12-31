plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
}

android {
    namespace = "com.xvpfoundation.xvp.android"
    compileSdk = 37
    ndkVersion = "29.0.14206865" // strips the native library of the SDK
    defaultConfig {
        minSdk = 26
        targetSdk = 37
        versionCode = 6
        versionName = "0.4.0"
        // Those of the SDK. AndroidX has more, and a store would offer the app to devices on which nothing plays.
        ndk.abiFilters += listOf("arm64-v8a", "x86_64")
    }
    buildFeatures { compose = true }
    buildTypes { release { optimization { enable = true } } } // shrinks code and resources
    testOptions.unitTests {
        isIncludeAndroidResources = true
        all {
            it.systemProperty("robolectric.graphicsMode", "NATIVE") // or nothing is drawn
            it.environment("ANDROID_LOG_TAGS", "*:w") // or the system tells how long each picture took
        }
    }
    lint {
        warningsAsErrors = true
        // A new version of somebody else must not break our build.
        disable += listOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
    }
}

kotlin { compilerOptions { allWarningsAsErrors = true } }

dependencies {
    implementation(project(":downloads"))
    implementation(project(":session"))
    implementation(project(":ui"))
    implementation(platform(libs.androidx.compose.bom)) // the newest Compose, while the SDK names an older one
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    debugImplementation(libs.androidx.compose.ui.test.manifest) // the empty activity of the tests on the JVM
    testImplementation(project(":test"))
    testImplementation(libs.androidx.compose.ui.test.junit4)
    testImplementation(libs.androidx.test.espresso)
    testImplementation(libs.kotlin.test.junit)
    testImplementation(libs.robolectric)
    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.test.espresso)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.kotlin.test.junit)
}

// The film is once in the repository, and every player takes it from there.
val sample = tasks.register<CopyFiles>("sample") { files.from("../../samples/night-signal.mp4") }

androidComponents.onVariants { it.sources.assets?.addGeneratedSourceDirectory(sample, CopyFiles::output) }
