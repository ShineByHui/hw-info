#!/usr/bin/env bash
set -euo pipefail

# 把 macOS .app 打成只读压缩的 dmg，内含「应用程序」文件夹的拖放快捷方式。
# 只用系统自带的 hdiutil 与 ditto，不需要证书，也不需要第三方打包工具。
#
# 用法：
#   ./scripts/bundle-dmg.sh                  # 先构建并签名，再打 dmg
#   SKIP_BUNDLE=1 ./scripts/bundle-dmg.sh    # 复用 dist/hw-info.app，只重新打 dmg
#   PROFILE=debug ./scripts/bundle-dmg.sh    # debug 构建（转发给 bundle-macos.sh）
#   SIGN=0 ./scripts/bundle-dmg.sh           # 不签名（转发）
#   REMOVE_APP=1 ./scripts/bundle-dmg.sh     # 打完删掉 dist/hw-info.app
#
# 产物：dist/hw-info-<版本>-macos.dmg
#       文件名保持 ASCII；包里的应用名与挂载后的卷名跟随系统首选语言
#       （简体中文为「系统硬件信息」，其余为 hw-info），可用 PRODUCT_NAME 覆盖。
#
# 拷贝 app 用 ditto 而不是 cp -R：后者可能丢扩展属性，复制出来的 app 签名会失效，
# Gatekeeper 评估不过。打好的 app 默认留在 dist，方便本地直接运行。

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# shellcheck source=macos-common.sh
source "$ROOT/scripts/macos-common.sh"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "bundle-dmg.sh 需要在 macOS 上运行" >&2
  exit 1
fi

APP="$ROOT/dist/hw-info.app"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
PRODUCT="$(product_name)"
DMG="$ROOT/dist/hw-info-$VERSION-macos.dmg"

if [[ "${SKIP_BUNDLE:-0}" == "1" ]]; then
  if [[ ! -d "$APP" ]]; then
    echo "SKIP_BUNDLE=1 但 $APP 不存在，请先运行 bundle-macos.sh" >&2
    exit 1
  fi
else
  "$ROOT/scripts/bundle-macos.sh"
fi

# 在临时目录里搭 dmg 的目录树，失败或中断时由 trap 清掉。
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/hw-info-dmg.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

ditto "$APP" "$STAGE/$PRODUCT.app"
ln -s /Applications "$STAGE/Applications"

rm -f "$DMG"
hdiutil create -quiet -volname "$PRODUCT" -srcfolder "$STAGE" -ov -format UDZO "$DMG"

if [[ "${REMOVE_APP:-0}" == "1" ]]; then
  rm -rf "$APP"
  echo "已删除 $APP（REMOVE_APP=1）"
fi

echo "磁盘映像 $DMG"
