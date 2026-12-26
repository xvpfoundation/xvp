pluginManagement {
    includeBuild("build-logic")
    repositories {
        // Google is asked only for what can be there. All the rest comes from Maven Central.
        google { content { includeGroupByRegex("""(androidx|com\.android|com\.google)(\..*)?""") } }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS // no module brings a repository of its own
    repositories {
        google { content { includeGroupByRegex("""(androidx|com\.android|com\.google)(\..*)?""") } }
        mavenCentral()
    }
}

rootProject.name = "XVP"

include(":core", ":downloads", ":ffmpeg", ":media3", ":player", ":reference", ":session", ":test", ":ui")

// The example app is beside those of the other platforms.
project(":player").projectDir = file("../../apps/android")
