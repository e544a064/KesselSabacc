import org.gradle.api.tasks.Exec

plugins {
	id("com.android.application")
}

val rustTargets = (
	providers.gradleProperty("rustTargets").orNull ?: "arm64-v8a,armeabi-v7a,x86_64"
).split(",").map { it.trim() }.filter { it.isNotEmpty() }

val releaseVersionName = (
	providers.gradleProperty("kesselVersionName").orNull?.takeIf { it.isNotBlank() } ?: "0.1.0"
)
val releaseVersionCode = (
	providers.gradleProperty("kesselVersionCode").orNull?.toIntOrNull() ?: 1
)
val releaseKeystorePath = (
	providers.environmentVariable("KESSEL_KEYSTORE_PATH").orNull?.takeIf { it.isNotBlank() }
)
val releaseKeystorePassword = (
	providers.environmentVariable("KESSEL_KEYSTORE_PASSWORD").orNull?.takeIf { it.isNotBlank() }
)
val releaseKeyAlias = (
	providers.environmentVariable("KESSEL_KEY_ALIAS").orNull?.takeIf { it.isNotBlank() }
)
val releaseKeyPassword = (
	providers.environmentVariable("KESSEL_KEY_PASSWORD").orNull?.takeIf { it.isNotBlank() }
)
val releaseSigningValues = listOf(
	releaseKeystorePath,
	releaseKeystorePassword,
	releaseKeyAlias,
	releaseKeyPassword,
)
val hasReleaseSigning = releaseSigningValues.all { it != null }
if (!hasReleaseSigning && releaseSigningValues.any { it != null }) {
	throw GradleException(
		"Android release signing requires KESSEL_KEYSTORE_PATH, KESSEL_KEYSTORE_PASSWORD, " +
		"KESSEL_KEY_ALIAS and KESSEL_KEY_PASSWORD",
	)
}

val cargoBin = File(System.getProperty("user.home"), ".cargo/bin")
val cargoCommand = File(cargoBin, "cargo").takeIf { it.exists() }?.absolutePath ?: "cargo"

fun findNdk(): String? {
	System.getenv("ANDROID_NDK_HOME")?.takeIf { it.isNotBlank() }?.let { return it }
	System.getenv("NDK_HOME")?.takeIf { it.isNotBlank() }?.let { return it }
	val sdk = System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT") ?: return null
	val ndkDir = File(sdk, "ndk")
	if (!ndkDir.isDirectory) return null
	return ndkDir.listFiles()?.filter { it.isDirectory }?.maxByOrNull { it.name }?.absolutePath
}

val buildRust = tasks.register<Exec>("buildRust") {
	group = "build"
	description = "Cross-compiles the Rust library for Android with cargo-ndk"
	workingDir = rootProject.projectDir.parentFile
	val jniDir = rootProject.file("app/src/main/jniLibs")
	val cmd = mutableListOf(cargoCommand, "ndk")
	rustTargets.forEach { target ->
		cmd.add("-t")
		cmd.add(target)
	}
	cmd.addAll(listOf("-o", jniDir.absolutePath, "build", "--release", "-p", "kessel-app", "--lib"))
	commandLine(cmd)
	doFirst {
		jniDir.mkdirs()
		findNdk()?.let { environment("ANDROID_NDK_HOME", it) }
	}
}

tasks.named("preBuild") {
	dependsOn(buildRust)
}
tasks.matching { it.name.startsWith("merge") && it.name.endsWith("JniLibFolders") }.configureEach {
	dependsOn(buildRust)
}

dependencies {
	implementation("androidx.appcompat:appcompat:1.7.0") {
		exclude(group = "org.jetbrains.kotlin", module = "kotlin-stdlib-jdk7")
		exclude(group = "org.jetbrains.kotlin", module = "kotlin-stdlib-jdk8")
	}
	implementation("androidx.camera:camera-camera2:1.4.2")
	implementation("androidx.camera:camera-core:1.4.2")
	implementation("androidx.camera:camera-lifecycle:1.4.2")
	implementation("androidx.camera:camera-view:1.4.2")
	implementation("androidx.core:core:1.13.1")
	implementation("androidx.games:games-activity:4.4.0")
	implementation("com.google.zxing:core:3.5.3")
}

android {
	namespace = "com.kesselsabacc.game"
	compileSdk = 35

	defaultConfig {
		applicationId = "com.kesselsabacc.game"
		minSdk = 24
		targetSdk = 35
		versionCode = releaseVersionCode
		versionName = releaseVersionName
	}

	signingConfigs {
		if (hasReleaseSigning) {
			create("release") {
				storeFile = file(releaseKeystorePath!!)
				storePassword = releaseKeystorePassword
				keyAlias = releaseKeyAlias
				keyPassword = releaseKeyPassword
			}
		}
	}

	buildTypes {
		release {
			isMinifyEnabled = false
			if (hasReleaseSigning) {
				signingConfig = signingConfigs.getByName("release")
			}
		}
	}

	compileOptions {
		sourceCompatibility = JavaVersion.VERSION_17
		targetCompatibility = JavaVersion.VERSION_17
	}

	sourceSets {
		getByName("main") {
			jniLibs.srcDir("src/main/jniLibs")
		}
	}
}
