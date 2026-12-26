import org.gradle.api.DefaultTask
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.TaskAction

/** Puts the version into the code. A `BuildConfig` could do that too, but every app would see it. */
@CacheableTask
abstract class WriteVersion : DefaultTask() {
    @get:Input abstract val version: Property<String>

    @get:OutputDirectory abstract val output: DirectoryProperty // AGP chooses it

    @TaskAction
    fun write() {
        val code = "package com.xvpfoundation.xvp\n\ninternal const val VERSION: String = \"${version.get()}\"\n"
        output.file("Version.kt").get().asFile.writeText(code)
    }
}
