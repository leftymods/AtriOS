import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val versionProps = Properties().apply {
    rootProject.file("version.properties").inputStream().use { load(it) }
}
val resolvedVersionName = (findProperty("appVersionName") as String?)?.takeIf { it.isNotBlank() }
    ?: versionProps.getProperty("versionName", "2.9.4")
val resolvedVersionCode = (findProperty("appVersionCode") as String?)?.toIntOrNull()
    ?: versionProps.getProperty("versionCode", "2090499").toInt()

android {
    namespace = "com.leftymods.atrios"
    compileSdk = 37
    compileSdkMinor = 1

    defaultConfig {
        applicationId = "com.leftymods.atrios"
        minSdk = 26
        targetSdk = 37
        versionCode = resolvedVersionCode
        versionName = resolvedVersionName
    }

    signingConfigs {
        // Both build types are signed with the project key (kept intentionally).
        getByName("debug") {
            storeFile = file("atrios-signing.jks")
            storePassword = "atrios2026"
            keyAlias = "atrios"
            keyPassword = "atrios2026"
        }
        create("release") {
            storeFile = file("atrios-signing.jks")
            storePassword = "atrios2026"
            keyAlias = "atrios"
            keyPassword = "atrios2026"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            signingConfig = signingConfigs.getByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.core:core-ktx:1.19.1")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20260814")
}
