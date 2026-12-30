import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val storeFilePath = System.getenv("FLUIDBEAM_STORE_FILE")
val storePassword = System.getenv("FLUIDBEAM_STORE_PASSWORD")
val keyAlias = System.getenv("FLUIDBEAM_KEY_ALIAS")
val keyPassword = System.getenv("FLUIDBEAM_KEY_PASSWORD")

android {
    namespace = "com.asif.fluidbeam"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.asif.fluidbeam"
        minSdk = 30 // Android 10+; scope targets Android 11+ devices cleanly
        targetSdk = 35
        versionCode = 1
        versionName = "0.2.0-phase2"
    }

    signingConfigs {
        create("release") {
            if (!storeFilePath.isNullOrBlank()) {
                storeFile = file(storeFilePath)
                storePassword = System.getenv("FLUIDBEAM_STORE_PASSWORD")
                keyAlias = System.getenv("FLUIDBEAM_KEY_ALIAS")
                keyPassword = System.getenv("FLUIDBEAM_KEY_PASSWORD")
                enableV1Signing = true
                enableV2Signing = true
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            if (!storeFilePath.isNullOrBlank()) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("net.java.dev.jna:jna:5.15.0@aar")
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}
