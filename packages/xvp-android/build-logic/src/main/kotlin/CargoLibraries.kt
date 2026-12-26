import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.ProjectLayout
import org.gradle.api.provider.Property
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.Internal
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations

/** Builds native libraries for each ABI with `cargo xtask`. */
@CacheableTask
abstract class CargoLibraries @Inject constructor(private val exec: ExecOperations, layout: ProjectLayout) : DefaultTask() {
    private val repository = layout.settingsDirectory.dir("../..")

    // Whole folders. One file too few would ship an old library without a word.
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE)
    val sources = listOf("crates", "xtask", "script", "codecs", ".cargo").map(repository::dir) +
        listOf("Cargo.toml", "Cargo.lock", "rust-toolchain.toml").map(repository::file)
    @get:Input abstract val command: Property<String>
    @get:Input abstract val ndkVersion: Property<String>
    @get:Internal abstract val sdk: DirectoryProperty // its path says nothing about the result
    @get:OutputDirectory abstract val output: DirectoryProperty // AGP chooses it

    @TaskAction
    fun build() {
        exec.exec {
            workingDir = repository.asFile
            environment("ANDROID_HOME", sdk.get().asFile.path)
            commandLine("sh", "script/xtask.sh", command.get(), "--out", output.get().asFile.path)
        }
    }
}
