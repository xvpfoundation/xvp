plugins { id("xvp.library") }

description = "Lets an XVP player stand in as a player of Media3."

android {
    namespace = "com.xvpfoundation.xvp.media3"
    defaultConfig {
        aarMetadata { // Media3 1.11 asks for this
            minCompileSdk = 36
            minAgpVersion = "8.9.1"
        }
    }
    testOptions.unitTests.isIncludeAndroidResources = true // a session needs its texts and icons in Robolectric
    sourceSets.getByName("androidTest").assets.directories += "../../../testdata" // no task fills it, so this is enough
}

dependencies {
    api(project(":core"))
    api(libs.androidx.media3.common)
    testImplementation(project(":test"))
    testImplementation(libs.androidx.core)
    testImplementation(libs.androidx.media3.session)
    testImplementation(libs.androidx.media3.ui)
    testImplementation(libs.kotlin.test.junit)
    testImplementation(libs.robolectric)
    androidTestImplementation(libs.androidx.core)
    androidTestImplementation(libs.androidx.media3.session)
    androidTestImplementation(libs.androidx.media3.ui)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.kotlin.test.junit)
}
