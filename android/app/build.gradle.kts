import java.util.Properties

plugins {
    id("com.android.application")
}

// Versjon og oppdaterings-URL kan settes fra release-skriptet:
//   gradle assembleRelease -PversionCode=3 -PversionName=0.3 -PupdateUrl=https://…/latest.json
val appVersionCode = (findProperty("versionCode") as String?)?.toInt() ?: 200
val appVersionName = (findProperty("versionName") as String?) ?: "0.2.0"
// Standard: GitHub-repoet i ../release.conf (GITHUB_REPO=brukernavn/repo).
val repoFromConf = rootProject.file("../release.conf").takeIf { it.exists() }?.readLines()
    ?.firstOrNull { it.startsWith("GITHUB_REPO=") }?.substringAfter("=")?.trim()?.takeIf { it.isNotEmpty() }
val updateUrl = (findProperty("updateUrl") as String?)
    ?: repoFromConf?.let { "https://github.com/$it/releases/latest/download/latest.json" } ?: ""

// Release-nøkkelen ligger utenfor git (keystore.properties + mobilkamera-release.jks).
// Mister du den, kan ikke appen oppdatere seg selv lenger, så ta vare på den.
val keystoreProps = Properties().apply {
    val f = rootProject.file("keystore.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}

android {
    namespace = "no.mobilkamera"
    compileSdk = 36

    defaultConfig {
        applicationId = "no.mobilkamera"
        minSdk = 26
        targetSdk = 36
        versionCode = appVersionCode
        versionName = appVersionName
        buildConfigField("String", "UPDATE_URL", "\"$updateUrl\"")
    }

    buildFeatures {
        buildConfig = true
    }

    signingConfigs {
        create("release") {
            if (keystoreProps.isNotEmpty()) {
                storeFile = rootProject.file(keystoreProps.getProperty("storeFile"))
                storePassword = keystoreProps.getProperty("storePassword")
                keyAlias = keystoreProps.getProperty("keyAlias")
                keyPassword = keystoreProps.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            signingConfig = if (keystoreProps.isNotEmpty()) signingConfigs.getByName("release") else signingConfigs.getByName("debug")
        }
    }
}
