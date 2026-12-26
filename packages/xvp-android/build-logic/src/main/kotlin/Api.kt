@file:OptIn(ExperimentalBuildToolsApi::class)

import com.android.build.api.artifact.ScopedArtifact
import com.android.build.api.variant.LibraryAndroidComponentsExtension
import com.android.build.api.variant.ScopedArtifacts
import java.io.File
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.Project
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.Directory
import org.gradle.api.file.RegularFile
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.ListProperty
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.Classpath
import org.gradle.api.tasks.Copy
import org.gradle.api.tasks.InputFile
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputFile
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.kotlin.dsl.assign
import org.gradle.kotlin.dsl.register
import org.gradle.kotlin.dsl.the
import org.jetbrains.kotlin.buildtools.api.ExperimentalBuildToolsApi
import org.jetbrains.kotlin.buildtools.api.KotlinToolchains
import org.jetbrains.kotlin.buildtools.api.abi.AbiValidationToolchain.Companion.abiValidation
import org.jetbrains.kotlin.buildtools.api.abi.dumpJvmAbiToStringOperation
import org.jetbrains.kotlin.gradle.plugin.getKotlinPluginVersion

/** Adds dumpApi, checkApi and updateApi. Kotlin's own abiValidation() does not see Android libraries yet (KT-83410). */
internal fun Project.recordApi() {
    val abiTools = configurations.detachedConfiguration(
        dependencies.create("org.jetbrains.kotlin:kotlin-build-tools-impl:${getKotlinPluginVersion()}"),
    )
    val android = the<LibraryAndroidComponentsExtension>()
    android.onVariants(android.selector().withBuildType("release")) { variant ->
        val dumpApi = tasks.register<DumpApi>("dumpApi") {
            tools.from(abiTools)
            dump = layout.buildDirectory.file("api/${project.name}.api")
        }
        variant.artifacts.forScope(ScopedArtifacts.Scope.PROJECT).use(dumpApi)
            .toGet(ScopedArtifact.CLASSES, DumpApi::jars, DumpApi::directories)
        tasks.register<Copy>("updateApi") {
            group = "verification"
            description = "Records the public API in the api folder."
            from(dumpApi)
            exclude { it.file.length() == 0L } // a module without classes has nothing to record
            into("api")
        }
        val checkApi = tasks.register<CheckApi>("checkApi") {
            group = "verification"
            description = "Compares the public API with the recorded one."
            dump = dumpApi.flatMap { it.dump }
            recorded.from("api/${project.name}.api")
            report = layout.buildDirectory.file("api/changes.txt")
            mustRunAfter("updateApi")
        }
        tasks.named("check") { dependsOn(checkApi) }
    }
}

/** Writes the public API of the compiled classes as text, in the format of Kotlin's own ABI validation. */
@CacheableTask
abstract class DumpApi : DefaultTask() {
    @get:Classpath abstract val jars: ListProperty<RegularFile>

    @get:Classpath abstract val directories: ListProperty<Directory>

    @get:Classpath abstract val tools: ConfigurableFileCollection

    @get:OutputFile abstract val dump: RegularFileProperty

    @TaskAction
    fun run() {
        // Compose keeps lambdas in classes of its own. Nobody can call them, and their names change with every edit.
        val classes = jars.get().map { it.asFile } +
            directories.get().flatMap { it.asFileTree.files }
                .filter { it.extension == "class" && !it.name.startsWith("ComposableSingletons") }
        val kotlin = KotlinToolchains.loadImplementation(tools.map { it.toPath() })
        dump.get().asFile.bufferedWriter().use { writer ->
            kotlin.createBuildSession().use {
                it.executeOperation(
                    kotlin.abiValidation.dumpJvmAbiToStringOperation(writer, classes.map(File::toPath)) {},
                )
            }
        }
    }
}

/** Fails when the public API is not the recorded one. */
@CacheableTask
abstract class CheckApi : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val dump: RegularFileProperty

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val recorded: ConfigurableFileCollection

    @get:OutputFile abstract val report: RegularFileProperty

    @TaskAction
    fun run() {
        val now = dump.get().asFile.readLines()
        val before = recorded.files.filter { it.isFile }.flatMap { it.readLines() }
        val changes = ((before - now.toSet()).map { "- ${it.trim()}" } + (now - before.toSet()).map { "+ ${it.trim()}" })
            .joinToString("\n")
        report.get().asFile.writeText(changes)
        if (now != before) throw GradleException("The public API changed. If you want this, run updateApi.\n$changes")
    }
}
