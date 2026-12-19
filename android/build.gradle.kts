plugins {
    id("com.android.application") version "9.5.2" apply false
    // AGP 9 compiles Kotlin itself (its Kotlin is 2.2.10): only the Compose compiler is added.
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10" apply false
}
