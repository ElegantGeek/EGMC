#!/usr/bin/env bash
# EGMC 0.1.2 纯客户端 SDK 发布集打包脚本。
# 前置：已执行 Rust/Android 构建并发布本地 maven（android/egmc/build/outputs/aar/egmc-release.aar 与 android/maven/.../0.1.2 存在）。
# 输出（dist/，仅纯 SDK 五件）：
#   EGMC-0.1.2.aar
#   EGMC-0.1.2-maven.zip
#   EGMC-0.1.2-src.tar.gz
#   EGMC-CHANGELOG-v0.1.2.md
#   EGMC-SHA256SUMS-v0.1.2.txt
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="0.1.2"
DIST="$ROOT/dist"
AAR_SRC="$ROOT/android/egmc/build/outputs/aar/egmc-release.aar"
MVN_ROOT="$ROOT/android/maven"
MVN_BASE="$MVN_ROOT/com/elegantgeek/egmc/egmc"
MVN_VER="$MVN_BASE/$VERSION"
PARENT_DIR="$(dirname "$ROOT")"
BASE_DIR="$(basename "$ROOT")"

for f in "$AAR_SRC" "$MVN_VER/egmc-$VERSION.aar" "$MVN_VER/egmc-$VERSION.pom" \
  "$MVN_BASE/maven-metadata.xml" "$ROOT/CHANGELOG.md" "$ROOT/README.md" "$ROOT/skills/egmc/SKILL.md"; do
  [ -f "$f" ] || { echo "ERROR: 缺少构建前置文件: $f" >&2; exit 1; }
done
for ext in .md5 .sha1 .sha256 .sha512; do
  [ -f "$MVN_VER/egmc-$VERSION.aar$ext" ] || { echo "ERROR: 缺少校验和: $MVN_VER/egmc-$VERSION.aar$ext" >&2; exit 1; }
  [ -f "$MVN_VER/egmc-$VERSION.pom$ext" ] || { echo "ERROR: 缺少校验和: $MVN_VER/egmc-$VERSION.pom$ext" >&2; exit 1; }
done
EXTRA_MVN="$(find "$MVN_BASE" -mindepth 1 -maxdepth 1 -type d ! -name "$VERSION" -printf '%f ' 2>/dev/null || true)"
if [ -n "$EXTRA_MVN" ]; then
  echo "ERROR: 本地 maven 存在历史版本残留，拒绝打包: $EXTRA_MVN" >&2
  exit 1
fi
if [ "$(grep -c '<version>' "$MVN_BASE/maven-metadata.xml" || true)" -ne 1 ]; then
  echo "ERROR: maven-metadata.xml 的 versions 必须仅含当前版本 $VERSION" >&2
  exit 1
fi

rm -rf "$DIST"
mkdir -p "$DIST"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/egmc-release-XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

# 1) Android AAR
cp "$AAR_SRC" "$DIST/EGMC-$VERSION.aar"

# 2) 本地 maven 仓库归档（当前版本产物 + 校验和 + metadata，不含历史版本）
python3 - "$DIST/EGMC-$VERSION-maven.zip" "$MVN_ROOT" "$VERSION" <<'PYZIP'
import pathlib, sys, zipfile
out, mvn_root, version = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3]
base = mvn_root / "com/elegantgeek/egmc/egmc"
ver_dir = base / version
files = sorted(p for p in ver_dir.iterdir() if p.is_file())
files += sorted(p for p in base.glob("maven-metadata.xml*") if p.is_file())
need = [f"egmc-{version}.aar", f"egmc-{version}.pom", "maven-metadata.xml"]
names = {p.name for p in files}
for n in need:
    if n not in names:
        raise SystemExit(f"ERROR: maven 归档缺文件: {n}")
with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED) as z:
    for p in files:
        z.write(p, p.relative_to(mvn_root).as_posix())
print(f"maven zip: {len(files)} 个条目")
PYZIP

# 3) 源码包（单一根 EGMC/；排除构建缓存、版本控制、私有发布材料与非源码产物）
TMP_TAR="$TMP_DIR/EGMC-$VERSION-src.tar.gz"
tar -C "$PARENT_DIR" -czf "$TMP_TAR" \
  --exclude="$BASE_DIR/.git" \
  --exclude="$BASE_DIR/dist" \
  --exclude="$BASE_DIR/target" \
  --exclude="$BASE_DIR/RELEASE.md" \
  --exclude="$BASE_DIR/.egr-cloud.json" \
  --exclude="$BASE_DIR/.idea" \
  --exclude="$BASE_DIR/.DS_Store" \
  --exclude="$BASE_DIR/android/.gradle" \
  --exclude="$BASE_DIR/android/.kotlin" \
  --exclude="$BASE_DIR/android/build" \
  --exclude="$BASE_DIR/android/egmc/build" \
  --exclude="$BASE_DIR/android/local.properties" \
  --exclude="*.iml" \
  --exclude="__pycache__" \
  --exclude="*.pyc" \
  --exclude="*.log" \
  --exclude="*.aab" \
  --exclude="*.ipa" \
  --exclude="*.zip" \
  --exclude="*.tar.gz" \
  --exclude="keystore.properties" \
  --exclude="*.jks" \
  --exclude="*.keystore" \
  --exclude="creds*.json" \
  --exclude=".curlrc-*" \
  "$BASE_DIR"
mv "$TMP_TAR" "$DIST/EGMC-$VERSION-src.tar.gz"

# 源码包自检：单一根、无私有材料/禁带项
tar -tzf "$DIST/EGMC-$VERSION-src.tar.gz" > "$TMP_DIR/src-list.txt"
if grep -v '^EGMC/' "$TMP_DIR/src-list.txt" | grep -q .; then
  echo "ERROR: 源码包存在非 EGMC/ 顶层条目" >&2
  grep -v '^EGMC/' "$TMP_DIR/src-list.txt" | head -5 >&2
  exit 1
fi
for forbid in 'RELEASE.md$' '\.egr-cloud\.json$' '/\.git/' '/target/' '/build/' '\.gradle/' '\.kotlin/' 'local\.properties$' '\.zip$' '\.tar\.gz$' '\.log$'; do
  if grep -Eq "$forbid" "$TMP_DIR/src-list.txt"; then
    echo "ERROR: 源码包含禁带项（$forbid）:" >&2
    grep -E "$forbid" "$TMP_DIR/src-list.txt" | head -5 >&2
    exit 1
  fi
done
for need in 'EGMC/README.md$' 'EGMC/CHANGELOG.md$' 'EGMC/Cargo.toml$' 'EGMC/skills/egmc/SKILL.md$' 'EGMC/skills/egmc/egmc.py$' 'EGMC/android/egmc/src/main/jniLibs/arm64-v8a/libegmc_jni.so$'; do
  grep -Eq "$need" "$TMP_DIR/src-list.txt" || { echo "ERROR: 源码包缺必要文件: $need" >&2; exit 1; }
done

# 4) 本版发布说明（从 CHANGELOG 0.1.2 段生成 + 本版构建产物校验表）
python3 - "$ROOT/CHANGELOG.md" "$DIST/EGMC-CHANGELOG-v$VERSION.md" "$DIST/EGMC-$VERSION.aar" "$DIST/EGMC-$VERSION-maven.zip" "$DIST/EGMC-$VERSION-src.tar.gz" "$VERSION" <<'PYNOTE'
import hashlib, pathlib, re, sys
src, out, aar, mzip, star, version = sys.argv[1:7]
text = pathlib.Path(src).read_text(encoding="utf-8")
m = re.search(rf"^## {re.escape(version)} .*?(?=^## |\Z)", text, re.S | re.M)
if not m:
    raise SystemExit(f"ERROR: CHANGELOG 缺 {version} 段")
section = m.group(0).rstrip()
def info(p):
    b = pathlib.Path(p).read_bytes()
    return len(b), hashlib.sha256(b).hexdigest()
rows = []
for label, path in [("EGMC-%s.aar" % version, aar), ("EGMC-%s-maven.zip" % version, mzip), ("EGMC-%s-src.tar.gz" % version, star)]:
    size, sha = info(path)
    rows.append(f"| `{label}` | {size} | `{sha}` |")
note = f"""# EGMC {version} 发布说明

> 本文件由 `CHANGELOG.md` 的 `{version}` 段与本次构建产物生成。验收命令：`bash scripts/verify.sh`。

{section}

## 本版构建产物校验

| 文件 | 大小（B） | SHA-256 |
| --- | ---: | --- |
{chr(10).join(rows)}

`EGMC-CHANGELOG-v{version}.md` 与 `EGMC-SHA256SUMS-v{version}.txt` 的校验值见校验单。
"""
pathlib.Path(out).write_text(note, encoding="utf-8")
print("release notes:", out)
PYNOTE

# 5) SHA-256 校验单（覆盖除自身外 4 件）
(
  cd "$DIST"
  sha256sum "EGMC-$VERSION.aar" "EGMC-$VERSION-maven.zip" "EGMC-$VERSION-src.tar.gz" "EGMC-CHANGELOG-v$VERSION.md" > "EGMC-SHA256SUMS-v$VERSION.txt"
  sha256sum -c "EGMC-SHA256SUMS-v$VERSION.txt"
)

# 最终自检：dist 恰好五件
EXPECTED="EGMC-$VERSION.aar EGMC-$VERSION-maven.zip EGMC-$VERSION-src.tar.gz EGMC-CHANGELOG-v$VERSION.md EGMC-SHA256SUMS-v$VERSION.txt"
ACTUAL="$(cd "$DIST" && ls -1 | sort | tr '\n' ' ' | sed 's/ $//')"
EXPECTED_SORTED="$(printf '%s\n' $EXPECTED | sort | tr '\n' ' ' | sed 's/ $//')"
if [ "$ACTUAL" != "$EXPECTED_SORTED" ]; then
  echo "ERROR: dist 文件集不符" >&2
  echo "  期望: $EXPECTED_SORTED" >&2
  echo "  实际: $ACTUAL" >&2
  exit 1
fi

echo "== 发布集（$DIST） =="
ls -l "$DIST"
echo "== 校验单 =="
cat "$DIST/EGMC-SHA256SUMS-v$VERSION.txt"