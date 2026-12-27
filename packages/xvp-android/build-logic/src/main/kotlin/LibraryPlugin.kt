import com.android.build.api.dsl.LibraryExtension
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.kotlin.dsl.assign
import org.gradle.kotlin.dsl.configure
import org.jetbrains.kotlin.gradle.dsl.JvmDefaultMode
import org.jetbrains.kotlin.gradle.dsl.KotlinAndroidProjectExtension
import org.jetbrains.kotlin.gradle.dsl.KotlinVersion

/** What all published artifacts must have in common. All else is in the script of the module. */
class LibraryPlugin : Plugin<Project> {
    override fun apply(project: Project): Unit = with(project) {
        pluginManager.apply("com.android.library") // compiles Kotlin by itself since AGP 9
        val artifact = if (name == "core") "xvp-android" else "xvp-android-$name"
        extensions.configure<LibraryExtension> {
            compileSdk = 37
            ndkVersion = "29.0.14206865" // also in xtask/src/android.rs, where a test names all other places
            defaultConfig {
                minSdk = 26
                aarMetadata { // what an app needs. Without this it is our own compileSdk
                    minCompileSdk = 35
                    minAgpVersion = "8.6.0"
                }
            }
            lint {
                warningsAsErrors = true
                // A new version of somebody else must not break our build.
                disable += listOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
            }
        }
        extensions.configure<KotlinAndroidProjectExtension> {
            explicitApi()
            coreLibrariesVersion = "2.3.21" // the standard library that apps get
            compilerOptions {
                languageVersion = KotlinVersion.KOTLIN_2_3 // an app with Kotlin 2.2 can read this, and no more
                apiVersion = KotlinVersion.KOTLIN_2_3
                moduleName = artifact // else it is "core", as in many other libraries
                jvmDefault = JvmDefaultMode.NO_COMPATIBILITY
                allWarningsAsErrors = true
                extraWarnings = true
                freeCompilerArgs.add("-Xreturn-value-checker=full")
            }
        }
        recordApi() // Api.kt: the tasks checkApi and updateApi
        describeApi(artifact) // Reference.kt: the task reference
        publishAs(artifact) // Publish.kt: the version of Cargo.toml, the POM, one version for all artifacts
        measureCoverage() // Coverage.kt: the task checkCoverage
    }
}
