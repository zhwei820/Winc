#!/usr/bin/env bash
# 构建 arm64 的 libwinc.so，用 Gradle 打成以调试密钥签名的 APK；给了 --install 时装到 adb 连着的
# 设备上并启动。
#
#   android/build.sh [--release] [--install]
#
# 需要 Android SDK（ANDROID_HOME，默认 ~/Library/Android/sdk 或 ~/Android/Sdk）中的 NDK 和
# platforms;android-35、JDK 17 及以上，以及 `rustup target add aarch64-linux-android`。
# 产物：target/android/winc-<版本>.apk。
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
profile=debug
install=0
for arg in "$@"; do
    case $arg in
        --release) profile=release ;;
        --install) install=1 ;;
        *) echo "用法：$0 [--release] [--install]" >&2; exit 2 ;;
    esac
done

sdk=${ANDROID_HOME:-}
if [ -z "$sdk" ]; then
    for dir in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
        [ -d "$dir" ] && sdk=$dir && break
    done
fi
[ -d "$sdk" ] || { echo "找不到 Android SDK，请设置 ANDROID_HOME" >&2; exit 1; }
export ANDROID_HOME=$sdk

ndk=$(ls -d "$sdk"/ndk/* | sort -V | tail -1)
case $(uname -s) in
    Darwin) host=darwin-x86_64 ;;
    *) host=linux-x86_64 ;;
esac
llvm="$ndk/toolchains/llvm/prebuilt/$host/bin"
# 与 minSdk 一致。
clang="$llvm/aarch64-linux-android26-clang"

# GameActivity 的 C++ 胶水层由 android-activity 用 cc 编译。
triple=aarch64-linux-android
export CC_aarch64_linux_android="$clang"
export CXX_aarch64_linux_android="$clang++"
export AR_aarch64_linux_android="$llvm/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$clang"
release_flag=
[ $profile = release ] && release_flag=--release
cargo build -p winc-android --target $triple $release_flag --manifest-path "$root/Cargo.toml"

out="$root/target/android"
libs="$out/jniLibs/arm64-v8a"
mkdir -p "$libs"
"$llvm/llvm-strip" -o "$libs/libwinc.so" "$root/target/$triple/$profile/libwinc.so"

version=$(cat "$root/VERSION")
IFS=. read -r major minor patch <<< "$version"
code=$((major * 1000000 + minor * 1000 + patch))
task=assembleDebug
[ $profile = release ] && task=assembleRelease
(cd "$root/android" && ./gradlew -q $task -PwincVersion="$version" -PwincVersionCode="$code")

apk="$out/winc-$version.apk"
cp "$root/android/app/build/outputs/apk/$profile/app-$profile.apk" "$apk"
echo "$apk"

if [ $install = 1 ]; then
    adb="$sdk/platform-tools/adb"
    "$adb" install -r "$apk"
    "$adb" shell am start -n si.winc/com.google.androidgamesdk.GameActivity
fi
