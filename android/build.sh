#!/usr/bin/env bash
# 构建 arm64 的 libwinc.so，打成用调试密钥签名的 APK；给了 --install 时装到 adb 连着的设备上并启动。
#
#   android/build.sh [--release] [--install]
#
# 需要 Android SDK（ANDROID_HOME，默认 ~/Library/Android/sdk 或 ~/Android/Sdk）中的 NDK、
# build-tools 和 platforms;android-35，以及 `rustup target add aarch64-linux-android`。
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

# 各取最新的版本。
ndk=$(ls -d "$sdk"/ndk/* | sort -V | tail -1)
tools=$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)
# 与 AndroidManifest.xml 的 targetSdkVersion 一致。
platform="$sdk/platforms/android-35/android.jar"
[ -f "$platform" ] || { echo "缺少 platforms;android-35" >&2; exit 1; }
case $(uname -s) in
    Darwin) host=darwin-x86_64 ;;
    *) host=linux-x86_64 ;;
esac
llvm="$ndk/toolchains/llvm/prebuilt/$host/bin"
# 与 minSdkVersion 一致。
clang="$llvm/aarch64-linux-android26-clang"

triple=aarch64-linux-android
export CC_aarch64_linux_android="$clang"
export AR_aarch64_linux_android="$llvm/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$clang"
release_flag=
[ $profile = release ] && release_flag=--release
cargo build -p winc-android --target $triple $release_flag --manifest-path "$root/Cargo.toml"

version=$(cat "$root/VERSION")
IFS=. read -r major minor patch <<< "$version"
code=$((major * 1000000 + minor * 1000 + patch))

out="$root/target/android"
stage="$out/stage"
rm -rf "$stage"
mkdir -p "$stage/lib/arm64-v8a"
"$llvm/llvm-strip" -o "$stage/lib/arm64-v8a/libwinc.so" "$root/target/$triple/$profile/libwinc.so"

apk="$out/winc-$version.apk"
# 调试版可调试：`adb shell run-as` 才能读私有目录中的 winc.log。
debug_mode=
[ $profile = debug ] && debug_mode=--debug-mode
"$tools/aapt2" link -o "$out/unaligned.apk" -I "$platform" $debug_mode \
    --manifest "$root/android/AndroidManifest.xml" \
    --version-code "$code" --version-name "$version"
# 动态库不压缩（-0）：extractNativeLibs="false" 要求从安装包直接映射。
(cd "$stage" && zip -q -0 -r "$out/unaligned.apk" lib)
# -P 16：动态库按 16 KB 对齐，16 KB 页的设备也能映射。
"$tools/zipalign" -f -P 16 4 "$out/unaligned.apk" "$out/aligned.apk"
"$tools/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
    --out "$apk" "$out/aligned.apk"
rm -f "$out/unaligned.apk" "$out/aligned.apk" "$apk.idsig"
echo "$apk"

if [ $install = 1 ]; then
    adb="$sdk/platform-tools/adb"
    "$adb" install -r "$apk"
    "$adb" shell am start -n si.winc/android.app.NativeActivity
fi
