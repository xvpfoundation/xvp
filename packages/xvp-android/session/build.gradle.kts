plugins { id("xvp.library") }

description = "Shows a player to Android: lock screen, notification, headsets and cars."

android {
    namespace = "com.xvpfoundation.xvp.session"
    resourcePrefix = "xvp_"
    testOptions.unitTests.isIncludeAndroidResources = true // for our texts and the manifest in Robolectric
}

dependencies {
    api(project(":core"))
    testImplementation(project(":test"))
    testImplementation(libs.kotlin.test.junit)
    testImplementation(libs.robolectric)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.kotlin.test.junit)
}
