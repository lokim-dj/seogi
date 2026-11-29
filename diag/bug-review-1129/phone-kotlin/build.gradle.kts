plugins { kotlin("jvm") version "2.0.21" }
kotlin { jvmToolchain(21) }
dependencies {
    // The real AOSP framework classes (Robolectric's android-all, not the SDK's stub jar), so plain
    // Java parts such as ContextWrapper and ComponentName run; native ones (Parcel, Binder) are not reached.
    compileOnly("org.robolectric:android-all:14-robolectric-10818077")
    testImplementation("org.robolectric:android-all:14-robolectric-10818077")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.9.0")
    testImplementation("junit:junit:4.13.2")
}
tasks.test {
    testLogging { events("passed", "failed"); exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL; showStandardStreams = true }
}
