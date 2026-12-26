plugins { id("xvp.library") }

description = "A player on a simulated engine, for tests on the JVM."

// Not "….test": that is the name of the core's own device tests.
android { namespace = "com.xvpfoundation.xvp.simulation" }

dependencies {
    api(project(":core"))
    api(libs.kotlinx.coroutines.test)
    testImplementation(libs.kotlin.test.junit)
    testImplementation(libs.okhttp.mockwebserver)
}
