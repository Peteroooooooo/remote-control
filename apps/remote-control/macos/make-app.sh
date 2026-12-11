#!/bin/bash
# Wraps a macOS remote-control binary into "Remote Control.app" (Info.plist,
# icon, code signature). macOS grants Screen Recording and Accessibility to
# the app, so hosting needs the bundle; viewing works from the bare binary too.
#
#   apps/remote-control/macos/make-app.sh [binary] [output dir]
#
# binary:     default target/debug/remote-control (build it first)
# output dir: default target/macos
# RC_BUILD_VERSION   the version to write (default: the workspace version)
# RC_SIGN_IDENTITY   codesign identity. Default: the development identity of
#                    dev-cert.sh when it exists, else ad hoc ("-"). Ad hoc
#                    signatures change with every build, and macOS then asks
#                    for the permissions again; a fixed identity keeps them.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
bin=${1:-$root/target/debug/remote-control}
out=${2:-$root/target/macos}
version=${RC_BUILD_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)}
identity=${RC_SIGN_IDENTITY:-}
sign_args=()
dev_kc="$HOME/Library/Keychains/rc-dev-signing.keychain-db"
dev_pw="$HOME/Library/Keychains/rc-dev-signing.password"
if [ -z "$identity" ] && [ -f "$dev_kc" ] && [ -f "$dev_pw" ]; then
    security unlock-keychain -p "$(cat "$dev_pw")" "$dev_kc"
    identity="Remote Control Dev"
    sign_args=(--keychain "$dev_kc")
fi
identity=${identity:--}

[ -x "$bin" ] || { echo "no binary at $bin (cargo build -p remote-control first)" >&2; exit 1; }

app="$out/Remote Control.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/remote-control"
sed "s/@VERSION@/$version/g" "$here/Info.plist" > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# The icon: the Windows .ico's largest picture, at every size an .icns has.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
sips -s format png "$root/apps/remote-control/assets/icon.ico" --out "$tmp/icon.png" >/dev/null
mkdir "$tmp/AppIcon.iconset"
for s in 16 32 128 256 512; do
    sips -z $s $s "$tmp/icon.png" --out "$tmp/AppIcon.iconset/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    sips -z $d $d "$tmp/icon.png" --out "$tmp/AppIcon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$tmp/AppIcon.iconset" -o "$app/Contents/Resources/AppIcon.icns"

codesign --force --sign "$identity" ${sign_args[@]+"${sign_args[@]}"} --identifier com.rc.remote-control "$app"
codesign --verify "$app"
echo "$app ($version, signed: $identity)"
