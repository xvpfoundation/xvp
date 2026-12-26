plugins { id("xvp.library") }

description = "Lets the player read and decode what only FFmpeg and dav1d know."

android {
    namespace = "com.xvpfoundation.xvp.ffmpeg"
    sourceSets.getByName("androidTest").assets.directories += "../../../testdata"
}

dependencies {
    api(project(":core"))
    androidTestImplementation(libs.kotlin.test.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.ext.junit)
}

// Next to the licence of our own part.
publishing.publications.named<MavenPublication>("release") {
    pom.licenses {
        license {
            name = "LGPL-2.1-or-later"
            url = "https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html"
        }
        license {
            name = "BSD-2-Clause"
            url = "https://opensource.org/license/bsd-2-clause"
        }
    }
}

val nativeLibraries =
    tasks.register<CargoLibraries>("nativeLibraries") {
        command = "android-ffmpeg"
        sdk = androidComponents.sdkComponents.sdkDirectory
        ndkVersion = android.ndkVersion
    }

// Finished ones can come from a folder, as in core: -PxvpFfmpegLibraries=/their/folder
val finished = providers.gradleProperty("xvpFfmpegLibraries")

val licenses =
    tasks.register<Licenses>("licenses") {
        texts.from(layout.settingsDirectory.dir("../../LICENSES").asFileTree)
        folder = "xvp-android-ffmpeg"
    }

androidComponents.onVariants { variant ->
    variant.sources.resources?.addGeneratedSourceDirectory(licenses, Licenses::output)
    val libraries = variant.sources.jniLibs
    if (finished.isPresent) {
        libraries?.addStaticSourceDirectory(finished.get())
    } else {
        libraries?.addGeneratedSourceDirectory(nativeLibraries, CargoLibraries::output)
    }
}
