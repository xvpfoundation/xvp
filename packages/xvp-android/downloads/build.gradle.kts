plugins { id("xvp.library") }

description = "Keeps films and streams on the device, for playing without a network."

android {
    namespace = "com.xvpfoundation.xvp.downloads"
    resourcePrefix = "xvp_"
    testOptions.unitTests.isIncludeAndroidResources = true // for our texts and the manifest in Robolectric
    sourceSets.getByName("androidTest").assets.directories += "../../../testdata" // no task fills it, so this is enough
}

dependencies {
    api(project(":core"))
    testImplementation(project(":test"))
    testImplementation(libs.kotlin.test.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.robolectric)
    androidTestImplementation(project(":test"))
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.kotlin.test.junit)
    androidTestImplementation(libs.kotlinx.coroutines.test)
}
