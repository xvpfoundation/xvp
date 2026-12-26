import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.FileSystemOperations
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.work.DisableCachingByDefault

/** Brings files from elsewhere in the repository into an app. */
@DisableCachingByDefault(because = "Copying is as fast as the cache")
abstract class CopyFiles @Inject constructor(private val disk: FileSystemOperations) : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.NAME_ONLY) abstract val files: ConfigurableFileCollection
    @get:OutputDirectory abstract val output: DirectoryProperty // AGP chooses it

    @TaskAction
    fun copy() {
        disk.sync {
            from(files)
            into(output)
        }
    }
}
