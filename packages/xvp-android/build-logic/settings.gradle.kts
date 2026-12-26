dependencyResolutionManagement {
    repositories {
        google { content { includeGroupByRegex("""(androidx|com\.android|com\.google)(\..*)?""") } }
        mavenCentral()
        gradlePluginPortal()
    }
    versionCatalogs { create("libs") { from(files("../gradle/libs.versions.toml")) } }
}

rootProject.name = "build-logic"
