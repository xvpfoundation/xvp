import com.android.build.api.dsl.LibraryExtension
import org.gradle.api.Project
import org.gradle.api.publish.PublishingExtension
import org.gradle.api.publish.maven.MavenPublication
import org.gradle.jvm.tasks.Jar
import org.gradle.kotlin.dsl.assign
import org.gradle.kotlin.dsl.configure
import org.gradle.kotlin.dsl.named
import org.gradle.kotlin.dsl.register

private const val SITE = "https://xvpfoundation.com"
private const val REPOSITORY = "https://github.com/xvpfoundation/xvp"

/**
 * Publishes the release variant as [artifact], with the version of the workspace, to a folder in the build. From there
 * `cargo xtask android-pack` takes it. It has all that Maven Central asks for, except the signatures.
 */
internal fun Project.publishAs(artifact: String) {
    pluginManager.apply("maven-publish")
    group = "com.xvpfoundation.xvp"
    version = providers.fileContents(layout.settingsDirectory.file("../../Cargo.toml")).asText.get()
        .substringAfter("[workspace.package]").substringAfter("version = \"").substringBefore('"')
    // An app that raises one artifact gets the others of the same release.
    val others = listOf("", "-ui", "-media3", "-session", "-downloads", "-ffmpeg", "-test").map { "xvp-android$it" }
    for (other in others - artifact) {
        dependencies.constraints.add("api", "$group:$other:$version")
    }
    extensions.configure<LibraryExtension> { publishing { singleVariant("release") { withSourcesJar() } } }
    // Maven Central wants this file. The documentation is on the site, so it is empty.
    val javadocJar = tasks.register<Jar>("javadocJar") { archiveClassifier = "javadoc" }
    extensions.configure<PublishingExtension> {
        publications.register<MavenPublication>("release") {
            artifactId = artifact
            artifact(javadocJar)
            pom {
                name = artifact
                description = provider { project.description }
                url = "$SITE/docs/android/"
                licenses {
                    license {
                        name = "MIT"
                        url = "$REPOSITORY/blob/main/LICENSE"
                    }
                }
                developers {
                    developer {
                        name = "XVP contributors"
                        url = SITE
                    }
                }
                scm {
                    url = REPOSITORY
                    connection = "scm:git:$REPOSITORY.git"
                }
            }
        }
        repositories.maven { url = uri(layout.settingsDirectory.dir("build/repo")) }
    }
    // AGP adds its component late. This waits for it without afterEvaluate.
    components.named { it == "release" }.configureEach {
        val component = this
        extensions.configure<PublishingExtension> { publications.named<MavenPublication>("release") { from(component) } }
    }
}
