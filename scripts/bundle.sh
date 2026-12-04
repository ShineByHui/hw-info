#!/usr/bin/env bash
set -euo pipefail

# 按当前系统打包，统一入口。
#
#   ./scripts/bundle.sh                 # release 构建
#   PROFILE=debug ./scripts/bundle.sh   # debug 构建
#
# macOS   -> dist/hw-info.app（默认 ad-hoc 签名）+ dist/hw-info-<版本>-macos.zip
# Linux   -> dist/hw-info-<版本>-linux-<架构>/ 和同名 .tar.gz
# Windows -> 在 PowerShell 里执行 scripts/bundle-windows.ps1
#
# 产物都在 dist/ 下，已被 .gitignore 忽略。

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

case "$(uname -s)" in
  Darwin)
    exec "$ROOT/scripts/bundle-macos.sh"
    ;;
  Linux)
    exec "$ROOT/scripts/bundle-linux.sh"
    ;;
  MINGW*|MSYS*|CYGWIN*)
    echo "Windows 请在 PowerShell 中执行：./scripts/bundle-windows.ps1" >&2
    exit 1
    ;;
  *)
    echo "不支持的平台：$(uname -s)" >&2
    exit 1
    ;;
esac
