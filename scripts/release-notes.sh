#!/usr/bin/env bash
set -euo pipefail

# 生成 Release 正文：标签附注 + 自上一个标签以来的提交信息。
#
# 用法：
#   ./scripts/release-notes.sh v0.1.21            # 打到终端预览
#   ./scripts/release-notes.sh v0.1.21 > notes.md # 写文件
#
# 为什么用提交信息而不是维护一份 CHANGELOG.md：项目约定提交信息就是单行中文、
# 描述改动目的，本身已经是可读的更新日志，再抄一遍只会多一处要同步的地方。
#
# 注意：需要完整历史与标签。CI 里 actions/checkout 必须设 fetch-depth: 0，
# 否则 git describe 找不到上一个标签，所有提交都会被当成首次发布列出来。

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

TAG="${1:-}"
if [[ -z "$TAG" ]]; then
  echo "用法：$0 <标签，如 v0.1.21>" >&2
  exit 2
fi

if ! git rev-parse -q --verify "refs/tags/$TAG" >/dev/null; then
  echo "找不到标签 $TAG；本地请先 git fetch --tags" >&2
  exit 1
fi

# 附注标签的说明；轻量标签取不到内容。去掉开头的版本号前缀，
# 因为 Release 标题本身就是版本号，重复一遍没有信息量。
NOTE="$(git tag -l --format='%(contents:subject)' "$TAG" |
  sed -E 's/^v?[0-9]+\.[0-9]+\.[0-9]+[[:space:]]*[：:][[:space:]]*//')"

# 上一个标签：本标签所在提交之前的最近标签。首个版本时为空。
PREV="$(git describe --tags --abbrev=0 "${TAG}^" 2>/dev/null || true)"

REPO="${GITHUB_REPOSITORY:-$(git remote get-url origin 2>/dev/null |
  sed -E 's#.*github\.com[:/](.*)\.git#\1#')}"

if [[ -n "$NOTE" ]]; then
  printf '### 更新内容\n\n%s\n\n' "$NOTE"
fi

printf '### 提交记录\n\n'
if [[ -n "$PREV" ]]; then
  git log --no-merges --pretty='- %s（%h）' "$PREV..$TAG"
  printf '\n**完整对比**：https://github.com/%s/compare/%s...%s\n' "$REPO" "$PREV" "$TAG"
else
  echo '首个正式版本，完整历史如下：'
  echo
  git log --no-merges --pretty='- %s（%h）' "$TAG"
  printf '\n**完整对比**：https://github.com/%s/commits/%s\n' "$REPO" "$TAG"
fi
