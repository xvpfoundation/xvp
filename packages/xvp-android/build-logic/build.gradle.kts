plugins { `kotlin-dsl` }

dependencies {
    implementation(libs.android.gradle.api)
    implementation(libs.kotlin.gradle.plugin) // newer than the Kotlin that AGP brings, so it wins
}

gradlePlugin {
    plugins.register("library") {
        id = "xvp.library"
        implementationClass = "LibraryPlugin"
    }
}
