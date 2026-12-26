// Loads each plugin once. The modules apply them without a version of their own.
plugins {
    id("xvp.library") apply false
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.compose.compiler) apply false
}
