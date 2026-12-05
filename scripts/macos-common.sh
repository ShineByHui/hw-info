#!/usr/bin/env bash
# macOS 打包脚本共用：应用在 Finder /「应用程序」里显示的名字。
#
# 简体中文（zh-Hans / zh_CN / zh_SG）用「系统硬件信息」，其余环境用 hw-info；
# 可以用 PRODUCT_NAME 直接覆盖。dmg 与 zip 的**文件名**保持 ASCII，
# 只有包内应用名与 dmg 卷名跟随语言。

# 首选语言是否简体中文。AppleLanguages 的第一项形如 zh-Hans-CN、zh-Hant-TW、en-US；
# AppleLocale 形如 zh_CN、zh_TW、en_US。
is_simplified_chinese() {
  local language locale
  language="$(defaults read -g AppleLanguages 2>/dev/null \
    | sed -n 's/^[[:space:]]*"\([^"]*\)".*/\1/p' | head -1)"
  locale="$(defaults read -g AppleLocale 2>/dev/null || true)"

  case "$language" in
    zh-Hans* | zh_CN* | zh_SG*) return 0 ;;
  esac
  case "$locale" in
    zh_CN* | zh_SG*) return 0 ;;
  esac
  case "${LC_ALL:-${LANG:-}}" in
    zh_CN* | zh_SG*) return 0 ;;
  esac
  return 1
}

# 应用名：Info.plist 的 CFBundleDisplayName、dmg 里的 .app 包名与卷名都用它。
product_name() {
  if [[ -n "${PRODUCT_NAME:-}" ]]; then
    printf '%s\n' "$PRODUCT_NAME"
    return 0
  fi
  if is_simplified_chinese; then
    printf '系统硬件信息\n'
  else
    printf 'hw-info\n'
  fi
}
