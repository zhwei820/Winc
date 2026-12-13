// libwinc.so 由 android/build.sh 用 cargo 构建，放在 target/android/jniLibs 中；这里只打包。
plugins {
    id("com.android.application")
}

android {
    namespace = "si.winc"
    compileSdk = 35

    defaultConfig {
        applicationId = "si.winc"
        minSdk = 26
        targetSdk = 35
        // 由 build.sh 按 VERSION 传入。
        versionCode = (findProperty("wincVersionCode") as String? ?: "1").toInt()
        versionName = findProperty("wincVersion") as String? ?: "0.0.0"
    }

    sourceSets["main"].jniLibs.srcDir(rootDir.resolve("../target/android/jniLibs"))

    buildTypes {
        // 发布版暂用调试密钥签名，只用于侧载安装。
        release {
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    // 版本须与 android-activity（经 winit 引入）内置的 C 胶水层一致，见其 README。
    implementation("androidx.games:games-activity:4.4.0")
    implementation("androidx.appcompat:appcompat:1.7.0")
    // 依赖里同时有 kotlin-stdlib 1.8 和旧的 kotlin-stdlib-jdk7/jdk8 1.6，类重复：按 BOM 对齐版本。
    implementation(platform("org.jetbrains.kotlin:kotlin-bom:1.8.22"))
}
