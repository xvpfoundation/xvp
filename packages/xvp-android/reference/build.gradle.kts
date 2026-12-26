// Writes the public API with its documentation as data, for the reference on the website. Never published.
plugins { id("org.jetbrains.kotlin.jvm") }

kotlin { jvmToolchain(21) }

dependencies {
    compileOnly(libs.dokka.core)
    compileOnly(libs.dokka.base)
}
