import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

// The watch app (issue #270): it records on the watch and hands each
// recording to Seogi on the paired phone. Same application id and the same
// signing key as the phone app, or Google Play services will not connect them.
val local = Properties().apply {
    val f = rootProject.file("local.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}
fun localValue(key: String, env: String): String? =
    local.getProperty(key)?.takeIf { it.isNotBlank() } ?: System.getenv(env)?.takeIf { it.isNotBlank() }

android {
    namespace = "io.github.lokimdj.seogi.wear"
    compileSdk = 36
    buildToolsVersion = "35.0.0"

    defaultConfig {
        applicationId = "io.github.lokimdj.seogi"
        // Wear OS 4 (Galaxy Watch4 and later, updated), as the phone needs Android 13.
        minSdk = 33
        targetSdk = 36
        // Apart from the phone's: one Play listing, a code each.
        versionCode = 100_001
        versionName = "0.1.0"
    }

    val storeFile = localValue("seogi.signing.storeFile", "SEOGI_SIGNING_STORE_FILE")
    signingConfigs {
        if (storeFile != null) {
            create("upload") {
                this.storeFile = file(storeFile)
                storePassword = localValue("seogi.signing.storePassword", "SEOGI_SIGNING_STORE_PASSWORD")
                    ?: localValue("seogi.signing.passwordFile", "SEOGI_SIGNING_PASSWORD_FILE")?.let { file(it).readText().trim() }
                keyAlias = localValue("seogi.signing.keyAlias", "SEOGI_SIGNING_KEY_ALIAS") ?: "upload"
                keyPassword = storePassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            if (storeFile != null) signingConfig = signingConfigs.getByName("upload")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures { compose = true }
    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    // Play services brings an old Fragment; activity results need 1.3 or later.
    implementation(libs.androidx.fragment)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.foundation)
    implementation(libs.wear.compose.material)
    implementation(libs.wear.compose.foundation)
    implementation(libs.wear.tiles)
    implementation(libs.wear.protolayout)
    implementation(libs.wear.ongoing)
    implementation(libs.concurrent.futures)
    implementation(libs.androidx.work.runtime)
    implementation(libs.play.services.wearable)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.coroutines.play.services)
    testImplementation(libs.junit)
}
