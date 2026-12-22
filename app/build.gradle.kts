plugins {
    id("com.android.application")
}

android {
    namespace = "dev.kbrd"
    compileSdk = 35
    ndkVersion = "29.0.14206865"

    defaultConfig {
        applicationId = "dev.kbrd"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1"
    }

    sourceSets["main"].jniLibs.directories.add(layout.buildDirectory.dir("rustJniLibs").get().asFile.path)
}

// ABI to Rust target; `-Pabis=x86_64` builds only the emulator's.
val rustTargets = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "x86_64" to "x86_64-linux-android",
)
val abis = (findProperty("abis") as String?)?.split(",") ?: rustTargets.keys.toList()

val cargoBuild = tasks.register("cargoBuild") {
    val rustDir = rootProject.file("rust")
    val out = layout.buildDirectory.dir("rustJniLibs")
    val ndk = androidComponents.sdkComponents.ndkDirectory
    inputs.dir(rustDir.resolve("src"))
    inputs.file(rustDir.resolve("Cargo.toml"))
    inputs.property("abis", abis)
    outputs.dir(out)
    doLast {
        val bin = ndk.get().asFile.resolve("toolchains/llvm/prebuilt/linux-x86_64/bin")
        for (abi in abis) {
            val target = rustTargets.getValue(abi)
            val clang = bin.resolve("$target${26}-clang").path
            val env = target.uppercase().replace('-', '_')
            providers.exec {
                workingDir = rustDir
                environment("CARGO_TARGET_${env}_LINKER", clang)
                environment("CC_${target.replace('-', '_')}", clang)
                commandLine("cargo", "build", "--release", "--target", target)
            }.result.get()
            val dest = out.get().dir(abi).asFile.apply { mkdirs() }.resolve("libkbrd.so")
            rustDir.resolve("target/$target/release/libkbrd.so").copyTo(dest, overwrite = true)
        }
    }
}

tasks.named("preBuild") { dependsOn(cargoBuild) }
