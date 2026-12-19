plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    compileSdk = 37
    namespace = "com.buneco.bunconnect"
    // Strips the Rust libraries (the debug ones are ~70 MB with symbols).
    ndkVersion = "30.0.16248370"
    defaultConfig {
        // Same id as the Tauri app: a release installs over it and keeps its pairings (same dataDir).
        applicationId = "com.buneco.bunconnect"
        // Android 11+: the app can write its own files to Download/ without a storage permission.
        minSdk = 30
        // 37 (Android 17) turns on local-network protection: LAN sockets then need a runtime
        // permission prompt. Stay on 36 until that prompt is added.
        targetSdk = 36
        versionCode = 2001
        versionName = "0.2.1"
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
    }
    buildTypes {
        getByName("debug") {
            // Installs next to the real app, with its own data.
            applicationIdSuffix = ".next"
        }
        getByName("release") {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    sourceSets {
        getByName("debug").jniLibs.directories += "build/rust/debug"
        getByName("release").jniLibs.directories += "build/rust/release"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
    }
}

// libbunc_shell.so from shell/, for both ABIs (the T81 tablet is 32-bit ARM).
for (type in listOf("debug", "release")) {
    val task = tasks.register<Exec>("cargo${type.replaceFirstChar { it.uppercase() }}") {
        workingDir = rootDir.parentFile // the repo root, the Cargo workspace
        environment("ANDROID_NDK_HOME", System.getenv("ANDROID_NDK_HOME") ?: System.getenv("NDK_HOME") ?: "")
        commandLine(
            listOf("cargo", "ndk", "-t", "arm64-v8a", "-t", "armeabi-v7a", "--platform", "30",
                "-o", "android/app/build/rust/$type", "build", "-p", "bunc-shell", "-j", "4") +
                if (type == "release") listOf("--release") else listOf(),
        )
    }
    tasks.configureEach {
        if (name == "merge${type.replaceFirstChar { it.uppercase() }}JniLibFolders") dependsOn(task)
    }
}

dependencies {
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3:1.5.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    // Phone as camera for the PC
    implementation("androidx.camera:camera-camera2:1.5.1")
    implementation("androidx.camera:camera-lifecycle:1.5.1")
    implementation("androidx.camera:camera-view:1.5.1")
    // QR and barcodes (pairing, Scan to PC): Google's scanner UI, no camera permission needed
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    // Play services bring Fragment 1.0, whose activity results are broken (release lint stops on it).
    implementation("androidx.fragment:fragment:1.8.9")
    testImplementation("junit:junit:4.13.2")
}
