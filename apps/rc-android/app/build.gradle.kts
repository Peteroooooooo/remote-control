import com.android.build.api.artifact.ArtifactTransformationRequest
import com.android.build.api.artifact.SingleArtifact
import java.io.FileInputStream
import java.util.Properties
import javax.inject.Inject

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val signingProps = Properties().apply {
    val homeCfg = file("${System.getProperty("user.home")}/.config/remote-control/android-signing.properties")
    if (homeCfg.isFile) {
        FileInputStream(homeCfg).use { load(it) }
    }
}

fun signingValue(envKey: String, propKey: String): String? =
    System.getenv(envKey)?.takeIf { it.isNotBlank() }
        ?: signingProps.getProperty(propKey)?.takeIf { it.isNotBlank() }

val releaseStorePath = signingValue("RC_ANDROID_KEYSTORE_PATH", "storeFile")
val releaseStorePass = signingValue("RC_ANDROID_KEYSTORE_PASSWORD", "storePassword")
val releaseKeyAlias = signingValue("RC_ANDROID_KEY_ALIAS", "keyAlias")
val releaseKeyPass = signingValue("RC_ANDROID_KEY_PASSWORD", "keyPassword")
val hasReleaseSigning = !releaseStorePath.isNullOrBlank() &&
    !releaseStorePass.isNullOrBlank() &&
    !releaseKeyAlias.isNullOrBlank() &&
    !releaseKeyPass.isNullOrBlank() &&
    file(releaseStorePath).isFile

val appVersionName = System.getenv("RC_BUILD_VERSION")
    ?.trim()
    ?.removePrefix("v")
    ?.takeIf { it.isNotEmpty() }
    ?: "0.1.0"

// 1.3.7-rc.1 -> 100300701, 1.3.7-rc.2 -> 100300702, 1.3.7 -> 100300799 (matches publish-release.mjs).
val appVersionCode = appVersionName.substringBefore('+').let { v ->
    val core = v.substringBefore('-').split('.').map { it.toIntOrNull() ?: 0 }
    val base = core.getOrElse(0) { 0 } * 1_000_000 + core.getOrElse(1) { 0 } * 1_000 + core.getOrElse(2) { 0 }
    val stage = if ('-' !in v) {
        99
    } else {
        (Regex("""(\d+)$""").find(v.substringAfter('-'))?.groupValues?.get(1)?.toIntOrNull() ?: 1)
            .coerceIn(1, 98)
    }
    (base * 100 + stage).coerceAtLeast(1)
}

// Where the app looks for the shared release manifest `latest.json` (comma-separated, tried in
// order; the PC updater reads the same files). RC_UPDATE_URL overrides it for local tests.
val updateManifestUrlOverride = System.getenv("RC_UPDATE_URL")?.trim()?.takeIf { it.isNotEmpty() }
val updateManifestUrls = updateManifestUrlOverride
    ?: listOf(
        "https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/latest.json",
        "https://raw.githubusercontent.com/Peteroooooooo/remote-control/release-manifests/latest.json",
        "https://github.com/Peteroooooooo/remote-control/releases/latest/download/latest.json",
    ).joinToString(",")
val updatePrereleaseManifestUrls = System.getenv("RC_UPDATE_PRERELEASE_URL")?.trim()?.takeIf { it.isNotEmpty() }
    ?: if (updateManifestUrlOverride != null) {
        ""
    } else {
        listOf(
            "https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/prerelease.json",
            "https://raw.githubusercontent.com/Peteroooooooo/remote-control/release-manifests/prerelease.json",
        ).joinToString(",")
    }

android {
    namespace = "com.rc.android"
    compileSdk = 35
    buildToolsVersion = "35.0.0"

    base {
        archivesName.set("remote-control")
    }

    defaultConfig {
        applicationId = "com.rc.android"
        minSdk = 29
        targetSdk = 35
        versionCode = appVersionCode
        versionName = appVersionName
        buildConfigField("String", "UPDATE_MANIFEST_URLS", "\"$updateManifestUrls\"")
        buildConfigField("String", "UPDATE_PRERELEASE_MANIFEST_URLS", "\"$updatePrereleaseManifestUrls\"")

        ndk {
            abiFilters += listOf("arm64-v8a")
        }
        resourceConfigurations += listOf("zh", "en")
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(releaseStorePath!!)
                storePassword = releaseStorePass
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPass
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
            excludes += listOf("**/libiroh.so", "**/libiroh_relay.so")
        }
        dex {
            // Keep Debug uncompressed for fastest local build/install; Release overrides to true below for smallest APK.
            useLegacyPackaging = false
        }
        resources {
            excludes += listOf("/META-INF/{AL2.0,LGPL2.1}", "DebugProbesKt.bin", "META-INF/*.version")
        }
    }
}

// Keep AGP's original APK for incremental packaging and transform only the release output.
// zipalign rewrites the ZIP, so the final signature must be applied after compression.
abstract class OptimizeReleaseApk @Inject constructor(
    private val processes: ExecOperations,
    private val files: FileSystemOperations,
) : DefaultTask() {
    @get:InputDirectory abstract val inputDir: DirectoryProperty
    @get:OutputDirectory abstract val outputDir: DirectoryProperty
    @get:Internal abstract val transformation: Property<ArtifactTransformationRequest<OptimizeReleaseApk>>
    @get:InputFile abstract val zipalign: RegularFileProperty
    @get:InputFile abstract val apkSigner: RegularFileProperty
    @get:Optional @get:InputFile abstract val keyStore: RegularFileProperty
    @get:Internal abstract val keyAlias: Property<String>
    @get:Internal abstract val storePassword: Property<String>
    @get:Internal abstract val keyPassword: Property<String>

    @TaskAction
    fun optimize() {
        files.sync {
            from(inputDir)
            into(outputDir)
            exclude("*.apk", "output-metadata.json")
        }
        transformation.get().submit(this) { artifact -> compress(File(artifact.outputFile)) }
    }

    private fun compress(apk: File): File {
        val result = outputDir.file(apk.name).get().asFile
        val aligned = File(temporaryDir, "aligned.apk")
        processes.exec {
            commandLine(zipalign.get().asFile, "-f", "-z", "-P", "16", "4", apk, aligned)
        }
        if (keyStore.isPresent) {
            processes.javaexec {
                classpath(apkSigner)
                mainClass.set("com.android.apksigner.ApkSignerTool")
                environment("RC_ANDROID_KEYSTORE_PASSWORD", storePassword.get())
                environment("RC_ANDROID_KEY_PASSWORD", keyPassword.get())
                // Match AGP's v2-only release signature for minSdk 29.
                args(
                    "sign", "--ks", keyStore.get().asFile, "--ks-key-alias", keyAlias.get(),
                    "--ks-pass", "env:RC_ANDROID_KEYSTORE_PASSWORD", "--key-pass", "env:RC_ANDROID_KEY_PASSWORD",
                    "--v1-signing-enabled", "false", "--v2-signing-enabled", "true",
                    "--v3-signing-enabled", "false", "--v4-signing-enabled", "false",
                    "--out", result, aligned,
                )
            }
        } else {
            aligned.copyTo(result)
        }
        logger.lifecycle("Release APK: ${apk.length()} -> ${result.length()} bytes")
        return result
    }
}

androidComponents {
    onVariants(selector().withBuildType("release")) { variant ->
        variant.packaging.dex.useLegacyPackaging.set(true)
        // Android Studio can supply its own signing credentials to AGP.
        if (providers.gradleProperty("android.injected.signing.store.file").isPresent) return@onVariants
        val buildTools = sdkComponents.sdkDirectory.map { it.dir("build-tools/${android.buildToolsVersion}") }
        val alignTool = if (System.getProperty("os.name").startsWith("Windows")) "zipalign.exe" else "zipalign"
        val optimize = tasks.register<OptimizeReleaseApk>("optimizeReleaseApk") {
            zipalign.set(buildTools.map { it.file(alignTool) })
            apkSigner.set(buildTools.map { it.file("lib/apksigner.jar") })
            if (hasReleaseSigning) {
                keyStore.set(file(releaseStorePath!!))
                keyAlias.set(releaseKeyAlias)
                storePassword.set(releaseStorePass)
                keyPassword.set(releaseKeyPass)
            }
        }
        val request = variant.artifacts.use(optimize)
            .wiredWithDirectories(OptimizeReleaseApk::inputDir, OptimizeReleaseApk::outputDir)
            .toTransformMany(SingleArtifact.APK)
        optimize.configure {
            transformation.set(request)
            // AGP's transform points profiles back into intermediates. Our APK and profile
            // filenames are identical, so keep the original, self-contained release metadata.
            val metadata = inputDir.file("output-metadata.json")
            val outputMetadata = outputDir.file("output-metadata.json")
            doLast {
                metadata.get().asFile.copyTo(outputMetadata.get().asFile, overwrite = true)
            }
        }
    }
}

// JVM tests dispatch to the actual, wire-free Rust editor/preview reducer.
tasks.withType<Test>().configureEach {
    inputs.files(fileTree("src/test/core"), fileTree("../../../crates/rc-mobile/src/input/gesture"),
        fileTree("../../../crates/rc-mobile/src/input/virtual_kbm"),
        fileTree("../../../crates/rc-mobile/src/input/keyboard"), fileTree("../../../crates/rc-mobile/src/input/gamepad"),
        file("../../../crates/rc-net/src/easytier_room.rs"),
        file("../../../crates/rc-mobile-ffi/src/input.rs"), file("../../../crates/rc-mobile-ffi/src/editor.rs"), file("../../../crates/rc-mobile-ffi/src/vkbm.rs"))
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.02.00")
    implementation(composeBom)

    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.activity:activity-compose:1.10.0")

    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material:material-icons-extended")

    // Offline QR code scanner (CameraX + lightweight C++ zxing-cpp, zero GMS required)
    val cameraXVersion = "1.4.1"
    implementation("androidx.camera:camera-core:$cameraXVersion")
    implementation("androidx.camera:camera-camera2:$cameraXVersion")
    implementation("androidx.camera:camera-lifecycle:$cameraXVersion")
    implementation("androidx.camera:camera-view:$cameraXVersion") {
        // PreviewView uses the platform theme. AppCompat brings an unused widget resource tree.
        exclude(group = "androidx.appcompat", module = "appcompat")
    }

    val zxing = "io.github.zxing-cpp:android:2.3.0"
    val qrLibrary = providers.environmentVariable("RC_ANDROID_ZXING_QR_SO").orNull
    if (qrLibrary == null) {
        implementation(zxing)
    } else {
        // Keep upstream's Kotlin API and consumer R8 rules. Replace only its bundled decoders.
        val nativeLibrary = file(qrLibrary)
        require(nativeLibrary.isFile && nativeLibrary.name == "libzxingcpp_android.so") {
            "RC_ANDROID_ZXING_QR_SO must point to the compiled libzxingcpp_android.so"
        }
        val upstream = configurations.detachedConfiguration(create(zxing)).apply {
            isTransitive = false
            attributes.attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage.JAVA_RUNTIME))
            attributes.attribute(Category.CATEGORY_ATTRIBUTE, objects.named(Category.LIBRARY))
        }
        val wrapper = zipTree(upstream.elements.map { it.single().asFile })
        val qrAar = tasks.register<Zip>("packageZxingQr") {
            archiveFileName.set("zxing-qr.aar")
            destinationDirectory.set(layout.buildDirectory.dir("zxing-qr"))
            isPreserveFileTimestamps = false
            isReproducibleFileOrder = true
            from(wrapper) { exclude("jni/**") }
            from(nativeLibrary) { into("jni/arm64-v8a") }
        }
        implementation(files(qrAar))
    }

    testImplementation("junit:junit:4.13.2")
    // Run the production snapshot parser on the JVM with Android's org.json implementation.
    testImplementation("com.vaadin.external.google:android-json:0.0.20131108.vaadin1")
}
