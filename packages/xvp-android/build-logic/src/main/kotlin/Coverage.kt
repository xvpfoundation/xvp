import com.android.build.api.dsl.LibraryExtension
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.Project
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFile
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.api.tasks.testing.Test
import org.gradle.kotlin.dsl.assign
import org.gradle.kotlin.dsl.configure
import org.gradle.kotlin.dsl.register
import org.gradle.kotlin.dsl.withType
import org.gradle.testing.jacoco.plugins.JacocoTaskExtension
import org.gradle.work.DisableCachingByDefault

/** Adds checkCoverage to each module that coverage.txt names. The tests on the JVM count, those on a device do not. */
internal fun Project.measureCoverage() {
    val list = providers.fileContents(layout.settingsDirectory.file("coverage.txt")).asText.get()
    val minimum = list.lines().find { it.startsWith("$name ") }?.substringAfter(' ') ?: return
    pluginManager.apply("jacoco")
    extensions.configure<LibraryExtension> { buildTypes.named("debug") { enableUnitTestCoverage = true } }
    tasks.withType<Test>().configureEach {
        extensions.configure<JacocoTaskExtension> {
            isIncludeNoLocationClasses = true // Robolectric loads our classes, and does not say from where
            excludes = listOf("jdk.internal.*")
        }
    }
    val checkCoverage = tasks.register<CheckCoverage>("checkCoverage") {
        group = "verification"
        description = "Compares how much of the code the tests run with coverage.txt."
        dependsOn("createDebugUnitTestCoverageReport")
        report = layout.buildDirectory.file("reports/coverage/test/debug/report.xml")
        least = minimum
    }
    tasks.named("check") { dependsOn(checkCoverage) }
}

/** Fails when the tests run fewer lines than before. */
@DisableCachingByDefault(because = "It only compares two numbers")
abstract class CheckCoverage : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val report: RegularFileProperty

    @get:Input abstract val least: Property<String>

    @TaskAction
    fun run() {
        // The last one is the sum of all.
        val lines = Regex("""type="LINE" missed="(\d+)" covered="(\d+)"""").findAll(report.get().asFile.readText()).last()
        val (missed, covered) = lines.destructured.toList().map(String::toInt)
        val share = 100.0 * covered / (covered + missed)
        logger.lifecycle("%s: the tests run %.2f%% of %d lines, without %d".format(path, share, covered + missed, missed))
        if (share < least.get().toDouble()) {
            throw GradleException(
                "The tests have to run ${least.get()}% of the lines. Test what you added, or say in the pull request why " +
                    "not, and lower the number in coverage.txt. index.html beside ${report.get()} shows the lines.",
            )
        }
    }
}
