pluginManagement {
    repositories {
        google { content { includeGroupByRegex("""(androidx|com\.android|com\.google)(\..*)?""") } }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {
        google { content { includeGroupByRegex("""(androidx|com\.android|com\.google)(\..*)?""") } }
        mavenCentral()
    }
    versionCatalogs { create("libs") { from(files("../../../../packages/xvp-android/gradle/libs.versions.toml")) } }
}

rootProject.name = "compare"

// The SDK comes from its sources, so that a repair can be measured at once. The app sees only what an app gets.
includeBuild("../../../../packages/xvp-android") {
    dependencySubstitution { substitute(module("com.xvpfoundation.xvp:xvp-android")).using(project(":core")) }
}
