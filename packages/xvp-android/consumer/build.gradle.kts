// An app as somebody else would write it, against what we publish: `gradle publish` first, then
// `gradle -p consumer -Pxvp=0.1.0 assembleRelease testDebugUnitTest`. It has only the plugin of Android, which brings
// Kotlin 2.2.10, the oldest that can read us. Leave these versions alone when ours go up.
plugins { id("com.android.application") version "9.5.3" }

// -Plow asks for no more than we promise to need.
val low = providers.gradleProperty("low").isPresent

android {
    namespace = "com.example.consumer"
    compileSdk = if (low) 35 else 37
    defaultConfig {
        minSdk = 26
        targetSdk = if (low) 35 else 37
    }
    // One of our own test clips, so that there is something to see without a network.
    sourceSets.getByName("main").assets.directories += "../../../testdata"
    buildTypes {
        release {
            optimization { enable = true }
            signingConfig = signingConfigs.getByName("debug") // so that it can be started
        }
    }
}

dependencies {
    val version = providers.gradleProperty("xvp").get()
    implementation("com.xvpfoundation.xvp:xvp-android-ui:$version")
    implementation("androidx.activity:activity:1.10.1")
    implementation("androidx.lifecycle:lifecycle-runtime:2.10.0")
    testImplementation("com.xvpfoundation.xvp:xvp-android-test:$version")
    testImplementation("junit:junit:4.13.2")
}
