#!/usr/bin/env bash
set -euo pipefail

# 构建 macOS .app 包，默认使用 ad-hoc 签名（本地可运行，无需证书）。
#
# 用法：
#   ./scripts/bundle-macos.sh                        # release + ad-hoc 签名
#   PROFILE=debug ./scripts/bundle-macos.sh          # debug 构建
#   SIGN=0 ./scripts/bundle-macos.sh                 # 不签名
#   CODESIGN_IDENTITY="Developer ID Application: …" ./scripts/bundle-macos.sh
#   MAKE_ZIP=1 ./scripts/bundle-macos.sh             # 额外输出 zip
#   MAKE_DMG=1 ./scripts/bundle-macos.sh             # 额外输出 dmg（转发给 bundle-dmg.sh）
#
# 产物：
#   dist/hw-info.app
#   dist/hw-info-<版本>-macos.zip / .dmg（按需）
#
# 分发给他人仍需 Developer ID 签名 + 公证，否则首次打开会被 Gatekeeper 拦截。

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# shellcheck source=macos-common.sh
source "$ROOT/scripts/macos-common.sh"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "bundle-macos.sh 需要在 macOS 上运行" >&2
  exit 1
fi

PROFILE="${PROFILE:-release}"
SIGN="${SIGN:-1}"
MAKE_ZIP="${MAKE_ZIP:-0}"
MAKE_DMG="${MAKE_DMG:-0}"
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
# Finder 与「应用程序」里显示的名字：简体中文环境为「系统硬件信息」，其余为 hw-info。
PRODUCT="$(product_name)"
APP="$ROOT/dist/hw-info.app"
BIN="$ROOT/target/$PROFILE/hw-info"
BUNDLE_ID="com.hwinfo.HardwareInfo"
MIN_MACOS="11.0"

if [[ "$PROFILE" == "release" ]]; then
  cargo build --release
else
  cargo build
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/hw-info"
chmod +x "$APP/Contents/MacOS/hw-info"
cp "$ROOT/README.md" "$APP/Contents/Resources/README.md"

if [[ ! -f "$ROOT/assets/app.icns" ]]; then
  echo "缺少 assets/app.icns，请先执行：cargo test icon::tests::writes_icns_file -- --ignored" >&2
  exit 1
fi
cp "$ROOT/assets/app.icns" "$APP/Contents/Resources/AppIcon.icns"

# 部分 Launch Services 路径仍会读取 PkgInfo。
printf 'APPL????' > "$APP/Contents/PkgInfo"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>CFBundleDisplayName</key><string>$PRODUCT</string>
  <key>CFBundleExecutable</key><string>hw-info</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>hw-info</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>LSMinimumSystemVersion</key><string>$MIN_MACOS</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST

if [[ "$SIGN" == "0" ]]; then
  echo "已跳过签名（SIGN=0）"
elif [[ "$CODESIGN_IDENTITY" == "-" ]]; then
  echo "使用 ad-hoc 签名（分发前请设置 CODESIGN_IDENTITY）"
  if ! codesign --force --options runtime --timestamp=none --sign - "$APP" >/dev/null 2>&1; then
    echo "ad-hoc 签名失败，应用仍可未签名运行" >&2
  fi
else
  echo "签名身份：$CODESIGN_IDENTITY"
  codesign --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$APP"
  codesign --verify --deep --strict --verbose=2 "$APP"
  spctl --assess --type execute --verbose=2 "$APP" || \
    echo "spctl 未通过（未公证时属正常）"
fi

if [[ "$MAKE_ZIP" == "1" ]]; then
  ZIP="$ROOT/dist/hw-info-$VERSION-macos.zip"
  rm -f "$ZIP"
  # --norsrc 去掉 ditto 附带的 AppleDouble 文件。
  ditto -c -k --keepParent --norsrc "$APP" "$ZIP"
  echo "压缩包   $ZIP"
fi

if [[ "$MAKE_DMG" == "1" ]]; then
  # dmg 的目录树、ditto 拷贝与 hdiutil 调用都收在 bundle-dmg.sh 里，
  # 这里只做转发，避免两份实现各自演化。
  SKIP_BUNDLE=1 "$ROOT/scripts/bundle-dmg.sh"
fi

echo "已打包 $APP"
