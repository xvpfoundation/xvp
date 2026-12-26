plugins { alias(libs.plugins.android.application) }

/** The newest version that the SDK knows. -Pmedia3=1.11.1 takes another one. */
val media3 = providers.gradleProperty("media3").orElse(libs.androidx.media3.common.map { it.version!! })

// One app three times. Only the folder of the flavor differs, and what it depends on.
android {
    namespace = "com.xvpfoundation.compare"
    compileSdk = 37
    ndkVersion = "29.0.14206865"
    defaultConfig {
        minSdk = 26
        targetSdk = 37
        versionCode = 1
        versionName = "1"
        ndk { abiFilters += "arm64-v8a" }
    }
    flavorDimensions += "player"
    productFlavors {
        register("none") { applicationIdSuffix = ".none" } // what the app needs without any player
        register("xvp") { applicationIdSuffix = ".xvp" }
        register("media3") {
            applicationIdSuffix = ".media3"
            versionName = media3.get()
        }
    }
    buildTypes {
        release {
            optimization { enable = true }
            signingConfig = signingConfigs.getByName("debug")
        }
    }
}

dependencies {
    "xvpImplementation"("com.xvpfoundation.xvp:xvp-android")
    "media3Implementation"(media3.map { "androidx.media3:media3-exoplayer:$it" })
    "media3Implementation"(media3.map { "androidx.media3:media3-exoplayer-hls:$it" })
    "media3Implementation"(media3.map { "androidx.media3:media3-exoplayer-dash:$it" })
    "media3Implementation"(media3.map { "androidx.media3:media3-ui:$it" })
}
