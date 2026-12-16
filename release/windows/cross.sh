#!/usr/bin/env bash
# Builds an unsigned NSIS installer for Windows from macOS or Linux, staged the same way as
# package.ps1. The MSI needs WiX 3, which runs only on Windows, so it is not built here.
# Needs cargo-xwin (`cargo install --locked cargo-xwin`), lld and llvm (`brew install lld llvm`),
# makensis (`brew install makensis`) and node.
set -euo pipefail

target=${1:-x86_64-pc-windows-msvc}
case "$target" in
  x86_64-pc-windows-msvc) platform=windows-x64 watch=x86_64-unknown-linux-musl nuget=x64 ;;
  aarch64-pc-windows-msvc) platform=windows-arm64 watch=aarch64-unknown-linux-musl nuget=arm64 ;;
  *) echo "unsupported Windows target: $target" >&2; exit 1 ;;
esac
# Homebrew's lld and llvm are keg-only, so lld-link and clang-cl are not on PATH by default.
if command -v brew >/dev/null; then
  for dir in "$(brew --prefix)"/opt/{llvm,lld}{,@*}/bin; do
    [[ -d "$dir" ]] && PATH="$dir:$PATH"
  done
fi
for tool in cargo-xwin makensis node lld-link clang-cl; do
  command -v "$tool" >/dev/null || { echo "missing $tool" >&2; exit 1; }
done

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
version=$(node release/common/version.mjs)
numeric=$(node --input-type=module -e "
  import { msiVersion } from '$root/release/common/config.mjs';
  console.log((msiVersion('$version').split('.').concat(['0','0','0','0'])).slice(0, 4).join('.'));
")

rustup target add "$target" "$watch" >/dev/null
cargo xwin build --release --locked --target "$target" -p winc -p winc-pty
release="$root/target/$target/release"
bundle="$release/bundle"
cargo xtask icons "$bundle/icons"
# winc-watch runs inside WSL; it is static and has no C code, so Rust's bundled linker suffices.
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
  cargo build --release --locked --target "$watch" -p winc-watch
# This build records no server manifest (WINC_REMOTE_SERVERS), so winc only finds the remote servers
# beside winc.exe; the Windows ones need MSVC and are skipped here.
cargo xtask server

# conpty.dll and OpenConsole.exe: the same pinned NuGet package as conpty.ps1.
conpty_version=$(sed -n "s/^\$version = '\(.*\)'$/\1/p" "$here/conpty.ps1")
conpty_sha=$(sed -n "s/^\$sha256 = '\(.*\)'$/\1/p" "$here/conpty.ps1")
id=microsoft.windows.console.conpty
package="$root/target/$id.$conpty_version.nupkg"
if [[ ! -f "$package" ]] || [[ $(shasum -a 256 "$package" | cut -d' ' -f1) != "$conpty_sha" ]]; then
  curl -fsSL --retry 3 -o "$package" \
    "https://api.nuget.org/v3-flatcontainer/$id/$conpty_version/$id.$conpty_version.nupkg"
fi
[[ $(shasum -a 256 "$package" | cut -d' ' -f1) == "$conpty_sha" ]] || {
  echo "unexpected SHA-256 for $package" >&2; exit 1; }
unzip -o -j -q "$package" "runtimes/win-$nuget/native/conpty.dll" \
  "build/native/runtimes/$nuget/OpenConsole.exe" -d "$release"

stage="$bundle/stage"
rm -rf "$stage"
mkdir -p "$stage/bin" "$stage/icons" "$stage/nsis" "$bundle/nsis"
for name in winc.exe winc-pty.exe conpty.dll OpenConsole.exe; do
  cp "$release/$name" "$stage/"
done
cp LICENSE NOTICE "$bundle/icons/winc.ico" "$here/path.ps1" "$stage/"
cp "$here/winc" "$here/winc.cmd" "$stage/bin/"
cp "$here"/icons/*.ico "$stage/icons/"
cp "$root/target/$watch/release/winc-watch" "$stage/"
cp "$root"/target/remote-server/winc-server-* "$stage/"
printf 'nsis\n' > "$stage/nsis/winc-installation"

out="$bundle/nsis/Winc-$version-$platform-setup.exe"
makensis -V2 -INPUTCHARSET UTF8 "-DVERSION=$version" "-DVIVERSION=$numeric" \
  "-DSOURCE=$stage" "-DOUT_FILE=$out" "$here/installer.nsi"
echo "$out"
