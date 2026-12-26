plugins {
    id("xvp.library")
    alias(libs.plugins.compose.compiler)
}

description = "Shows a player with Compose, and with views."

android {
    namespace = "com.xvpfoundation.xvp.ui"
    resourcePrefix = "xvp_"
    buildFeatures { compose = true }
    testOptions.unitTests {
        isIncludeAndroidResources = true
        all {
            it.systemProperty("robolectric.graphicsMode", "NATIVE") // or nothing is drawn
            it.environment("ANDROID_LOG_TAGS", "*:w") // or the system tells how long each picture took
        }
    }
    sourceSets.getByName("androidTest").assets.directories +=
        listOf("../../../testdata", "../core/src/androidTest/assets") // the clips of all platforms, and our stream
}

dependencies {
    api(project(":core"))
    api(libs.androidx.compose.foundation)
    api(libs.androidx.compose.runtime.retain)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    // The artifact names old versions, its tests run on new ones. The app in consumer/ covers the old ones.
    testImplementation(project(":test"))
    testImplementation(platform(libs.androidx.compose.bom))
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
    androidTestImplementation(libs.okhttp.mockwebserver)
    debugImplementation(platform(libs.androidx.compose.bom))
    debugImplementation(libs.androidx.compose.ui.test.manifest)
}
