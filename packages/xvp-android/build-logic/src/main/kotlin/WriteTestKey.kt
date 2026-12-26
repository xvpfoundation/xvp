import java.io.File
import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations
import org.gradle.work.DisableCachingByDefault

/**
 * Makes a key for "localhost" and a certificate that says so. With them, a device test can talk to an encrypted server
 * on the device itself. Every checkout makes its own, so no key is ever in git.
 */
@DisableCachingByDefault(because = "Nobody needs the key of somebody else")
abstract class WriteTestKey @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:OutputDirectory abstract val assets: DirectoryProperty // AGP chooses both
    @get:OutputDirectory abstract val resources: DirectoryProperty

    @TaskAction
    fun write() {
        val key = assets.file("localhost.p12").get().asFile
        key.delete()
        val names = listOf("-dname", "CN=localhost", "-ext", "san=dns:localhost")
        // The clock of a device can be behind that of this computer.
        val times = listOf("-startdate", "-2d", "-validity", "3650")
        val form = listOf("-keyalg", "EC", "-groupname", "secp256r1", "-sigalg", "SHA256withECDSA")
        keytool(key, listOf("-genkeypair") + names + times + form)
        val certificate = resources.file("raw/localhost.pem").get().asFile
        certificate.parentFile.mkdirs()
        keytool(key, listOf("-exportcert", "-rfc", "-file", certificate.path))
    }

    private fun keytool(key: File, arguments: List<String>) {
        exec.exec {
            executable = File(System.getProperty("java.home"), "bin/keytool").path
            // Android 8 does not know how Java encrypts such a file today.
            args("-J-Dkeystore.pkcs12.legacy")
            args(arguments)
            args("-alias", "localhost", "-keystore", key.path, "-storetype", "PKCS12", "-storepass", "localhost")
        }
    }
}
