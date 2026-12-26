import com.android.build.api.variant.LibraryAndroidComponentsExtension
import java.io.File
import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.Project
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.Classpath
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.kotlin.dsl.assign
import org.gradle.kotlin.dsl.project
import org.gradle.kotlin.dsl.register
import org.gradle.kotlin.dsl.the
import org.gradle.process.ExecOperations

private const val DOKKA = "2.3.1" // also in gradle/libs.versions.toml, for :reference

/** Adds `reference`, which reads the public API and its KDoc with Dokka. `script/reference.mjs` runs it. */
internal fun Project.describeApi(artifact: String) {
    val dokka = configurations.detachedConfiguration(
        dependencies.create("org.jetbrains.dokka:dokka-cli:$DOKKA"),
    )
    val plugins = configurations.detachedConfiguration(
        dependencies.create("org.jetbrains.dokka:dokka-base:$DOKKA"),
        dependencies.create("org.jetbrains.dokka:analysis-kotlin-symbols:$DOKKA"),
        dependencies.project(":reference"),
    )
    val android = the<LibraryAndroidComponentsExtension>()
    android.onVariants(android.selector().withBuildType("release")) { variant ->
        tasks.register<DescribeApi>("reference") {
            module = artifact
            sources.from("src/main/kotlin")
            libraries.from(variant.compileClasspath, android.sdkComponents.bootClasspath)
            tool.from(dokka)
            pluginFiles.from(plugins)
            output = layout.buildDirectory.dir("reference")
        }
    }
}

@CacheableTask
abstract class DescribeApi : DefaultTask() {
    @get:Input abstract val module: Property<String>

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Classpath abstract val libraries: ConfigurableFileCollection

    @get:Classpath abstract val tool: ConfigurableFileCollection

    @get:Classpath abstract val pluginFiles: ConfigurableFileCollection

    @get:OutputDirectory abstract val output: DirectoryProperty

    @get:Inject abstract val processes: ExecOperations

    @TaskAction
    fun run() {
        fun quoted(value: Any) = "\"" + value.toString().replace("\\", "\\\\").replace("\"", "\\\"") + "\""
        fun list(files: Iterable<File>) = files.filter { it.exists() }.joinToString(",", "[", "]") { quoted(it) }
        val settings = temporaryDir.resolve("dokka.json")
        settings.writeText(
            """
            {
              "moduleName": ${quoted(module.get())},
              "outputDir": ${quoted(output.get().asFile)},
              "failOnWarning": false,
              "offlineMode": true,
              "pluginsClasspath": ${list(pluginFiles)},
              "sourceSets": [{
                "sourceSetID": { "scopeId": ${quoted(module.get())}, "sourceSetName": "main" },
                "displayName": "main",
                "analysisPlatform": "jvm",
                "sourceRoots": ${list(sources)},
                "classpath": ${list(libraries)},
                "documentedVisibilities": ["PUBLIC", "PROTECTED"],
                "suppressInheritedMembers": true,
                "skipEmptyPackages": true,
                "noStdlibLink": true,
                "noJdkLink": true
              }]
            }
            """.trimIndent(),
        )
        processes.javaexec {
            classpath = tool
            mainClass = "org.jetbrains.dokka.MainKt"
            maxHeapSize = "2g"
            args(settings.path)
        }.assertNormalExitValue()
    }
}
