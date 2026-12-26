import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.FileSystemOperations
import org.gradle.api.provider.Property
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.work.DisableCachingByDefault

/** Brings licences into `META-INF/[folder]`. Apps leave out `META-INF/LICENSE`, because so many libraries have it. */
@DisableCachingByDefault(because = "it only copies")
abstract class Licenses @Inject constructor(private val files: FileSystemOperations) : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.NAME_ONLY) abstract val texts: ConfigurableFileCollection
    @get:Input abstract val folder: Property<String>
    @get:OutputDirectory abstract val output: DirectoryProperty // AGP chooses it

    @TaskAction
    fun copy() {
        files.sync {
            from(texts)
            into(output.dir("META-INF/${folder.get()}"))
        }
    }
}
