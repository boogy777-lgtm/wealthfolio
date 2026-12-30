import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

val uploadKeystorePath = System.getenv("WF_ANDROID_UPLOAD_KEYSTORE").orEmpty()
val uploadKeystorePassword = System.getenv("WF_ANDROID_UPLOAD_PASSWORD").orEmpty()
require(uploadKeystorePath.isBlank() == uploadKeystorePassword.isBlank()) {
    "Set both WF_ANDROID_UPLOAD_KEYSTORE and WF_ANDROID_UPLOAD_PASSWORD to sign Android releases"
}
val hasUploadSigning = uploadKeystorePath.isNotBlank()

val wealthfolioAndroidMinSdk = 24
val wealthfolioAndroidNdkVersion = "28.2.13676358"

extra["wealthfolioAndroidMinSdk"] = wealthfolioAndroidMinSdk.toString()
extra["wealthfolioAndroidNdkVersion"] = wealthfolioAndroidNdkVersion

android {
    compileSdk = 36
    namespace = "com.teymz.wealthfolio"
    ndkVersion = wealthfolioAndroidNdkVersion
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.teymz.wealthfolio"
        // A separate Android sandbox keeps the clean WF-01 profile and APK intact.
        val m5 = System.getenv("WF_M5_ARCHIVE") == "1"
        val recovery = System.getenv("WF_SWARM_005")
        if (recovery == "debug" || recovery == "release") {
            require(System.getenv("WF_SWARM_BENCH") == "1" && System.getenv("WF_FINAM_READONLY") != "1")
            applicationIdSuffix = ".swarm.recovery.$recovery"
            versionNameSuffix = "-recovery-$recovery"
        } else if (System.getenv("WF_SWARM_BENCH") == "1") {
            applicationIdSuffix = if (m5) ".swarm.m5" else ".swarm"
            versionNameSuffix = if (m5) "-swarm-m5" else "-swarm"
        } else if (System.getenv("WF_FINAM_READONLY") == "1") {
            applicationIdSuffix = if (m5) ".finam.m5" else ".finam"
            versionNameSuffix = if (m5) "-finam-m5" else "-finam"
        }
        minSdk = wealthfolioAndroidMinSdk
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    signingConfigs {
        if (hasUploadSigning) {
            create("release") {
                keyAlias = "upload"
                keyPassword = uploadKeystorePassword
                storeFile = file(uploadKeystorePath)
                storePassword = uploadKeystorePassword
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (hasUploadSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
            isMinifyEnabled = true
            proguardFiles(
                *fileTree(".") { include("**/*.pro") }
                    .plus(getDefaultProguardFile("proguard-android-optimize.txt"))
                    .toList().toTypedArray()
            )
        }
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    buildFeatures {
        buildConfig = true
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = "tauri.build.gradle.kts")
