// A build of its own: it knows nothing of the one around it but the folder that this one publishes to.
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
        exclusiveContent {
            forRepository { maven { url = uri("../build/repo") } }
            filter { includeGroup("com.xvpfoundation.xvp") }
        }
        google { content { includeGroupByRegex("""(androidx|com\.android|com\.google)(\..*)?""") } }
        mavenCentral()
    }
}

rootProject.name = "consumer"
