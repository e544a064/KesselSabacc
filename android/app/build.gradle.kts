import org.gradle.api.tasks.Exec

plugins {
	id("com.android.application")
}

val rustTargets = (
	providers.gradleProperty("rustTargets").orNull ?: "arm64-v8a,armeabi-v7a,x86_64"
).split(",").map { it.trim() }.filter { it.isNotEmpty() }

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

android {
	namespace = "com.kesselsabacc.game"
	compileSdk = 35

	defaultConfig {
		applicationId = "com.kesselsabacc.game"
		minSdk = 24
		targetSdk = 35
		versionCode = 1
		versionName = "0.1.0"
	}

	buildTypes {
		release {
			isMinifyEnabled = false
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
