#!/usr/bin/env bash
# EGMC（Elegant Geek MCP Client）0.1.2 纯客户端 SDK 验收脚本。
# 步骤：Rust build / test（计数基线）/ doc / fmt+clippy；
# Android AAR 与本地 maven（POM、校验和、metadata、AAR 公共类、.so ELF/JNI 符号）；
# Android JVM 测试结果；发布集五件与 SHA-256 校验单；文档 / 版本 / skill 双副本一致性。
# 用法：
#   scripts/verify.sh                 # 全量验收（需先完成构建与 package-release.sh）
#   scripts/verify.sh --skip-android  # 仅 Rust 侧验收
# 退出码：全部硬性检查通过为 0；存在失败为 1。WARN 不计入失败。
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

SKIP_ANDROID=0
for arg in "$@"; do
  case "$arg" in
    --skip-android) SKIP_ANDROID=1 ;;
    *) echo "未知参数: $arg" >&2; exit 2 ;;
  esac
done

# ---------- 0.1.2 基线快照（2026-12-30） ----------
VERSION="0.1.2"
SKILL_VERSION="$(sed -n 's/^  version: "\(.*\)"/\1/p' skills/egmc/SKILL.md | head -1)"
[ -n "$SKILL_VERSION" ] || { echo "ERROR: 无法从 skills/egmc/SKILL.md 读取 version" >&2; exit 2; }
BASE_AAR_SIZE=1943941
BASE_AAR_SHA="40b635cd32978b0d97040b5c079a677350a9a79266e2a05f82130085a1a69ddc"
BASE_POM_SIZE=914
BASE_POM_SHA="a590e4886800a5e8e50be86f8d6a01376d49cc037acebed998653ed15cb671f6"
BASE_SO_SIZE=5119032
BASE_SO_SHA="43c9ca3bddc2d4edbc12342afc2dacce66f85c54a3455705a44007bcf5a32cab"
BASE_TESTS_UNIT_MIN=30
BASE_DOCTEST_MIN=1
BASE_JVM_TESTS_MIN=10
BASE_JVM_SUITES_MIN=3
BASE_JNI_SYMBOLS=17

PASS=0
FAIL=0
WARN=0

ok()   { echo "✅ PASS  $1"; PASS=$((PASS + 1)); }
bad()  { echo "❌ FAIL  $1"; FAIL=$((FAIL + 1)); }
warn() { echo "⚠️  WARN  $1"; WARN=$((WARN + 1)); }

run() {
  RC=0
  "$@" || RC=$?
}

dep_block() { # $1=artifactId $2=pom
  awk -v a="$1" '
    /<dependency>/ { buf=$0; inblk=1; next }
    inblk { buf=buf "\n" $0 }
    /<\/dependency>/ {
      if (inblk && buf ~ "<artifactId>" a "</artifactId>") print buf
      inblk=0; buf=""
    }
  ' "$2"
}

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/egmc-verify-XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "=========================================================="
echo " EGMC verify (pure client SDK) — $(date '+%Y-%m-%d %H:%M:%S %Z')"
echo " root: $ROOT"
echo "=========================================================="

# ---------- 1. Rust 构建 ----------
echo
echo "== 1/8 cargo build --workspace --offline =="
run cargo build --workspace --offline
[ "$RC" -eq 0 ] && ok "cargo build --workspace --offline" || bad "cargo build --workspace --offline"

# ---------- 2. Rust 测试 ----------
echo
echo "== 2/8 cargo test --workspace --offline（解析 passed/failed/doctest） =="
TEST_LOG="$TMP_DIR/cargo-test.log"
RC=0
cargo test --workspace --offline >"$TEST_LOG" 2>&1 || RC=$?
cat "$TEST_LOG"
EVAL_OUT="$(python3 - "$TEST_LOG" <<'PYTEST'
import re, sys
text = open(sys.argv[1], encoding="utf-8", errors="replace").read()
unit = doc = fail = 0
in_doc = False
for line in text.splitlines():
    if re.match(r"^\s*Doc-tests", line):
        in_doc = True
        continue
    m = re.search(r"test result:\s+(\w+)\.\s+(\d+) passed;\s+(\d+) failed;", line)
    if m:
        passed, failed = int(m.group(2)), int(m.group(3))
        if in_doc:
            doc += passed
        else:
            unit += passed
        fail += failed
        in_doc = False
print(f"UNIT_PASSED={unit} DOCTEST_PASSED={doc} TEST_FAILED={fail}")
PYTEST
)"
eval "$EVAL_OUT"
echo "  解析：单测/集成 passed=$UNIT_PASSED，doctest passed=$DOCTEST_PASSED，failed=$TEST_FAILED"
[ "$RC" -eq 0 ] || bad "cargo test --workspace --offline 退出码非 0"
[ "$TEST_FAILED" -eq 0 ] || bad "cargo test 存在失败用例（failed=$TEST_FAILED）"
[ "$UNIT_PASSED" -ge "$BASE_TESTS_UNIT_MIN" ] || bad "单测 passed=$UNIT_PASSED < 基线 $BASE_TESTS_UNIT_MIN"
[ "$DOCTEST_PASSED" -ge "$BASE_DOCTEST_MIN" ] || bad "doctest passed=$DOCTEST_PASSED < 基线 $BASE_DOCTEST_MIN"
if [ "$RC" -eq 0 ] && [ "$TEST_FAILED" -eq 0 ] && [ "$UNIT_PASSED" -ge "$BASE_TESTS_UNIT_MIN" ] && [ "$DOCTEST_PASSED" -ge "$BASE_DOCTEST_MIN" ]; then
  ok "cargo test：单测/集成 $UNIT_PASSED ≥ $BASE_TESTS_UNIT_MIN，doctest $DOCTEST_PASSED ≥ $BASE_DOCTEST_MIN，failed=0"
fi

# ---------- 3. Rust 文档 ----------
echo
echo "== 3/8 cargo doc --workspace --no-deps --offline =="
run cargo doc --workspace --no-deps --offline
[ "$RC" -eq 0 ] && ok "cargo doc --workspace --no-deps --offline" || bad "cargo doc --workspace --no-deps --offline"

# ---------- 4. 格式与 lint ----------
echo
echo "== 4/8 cargo fmt --check / cargo clippy =="
run cargo fmt --all -- --check
[ "$RC" -eq 0 ] && ok "cargo fmt --all -- --check" || bad "cargo fmt --all -- --check"
CLIPPY_LOG="$TMP_DIR/clippy.log"
RC=0
cargo clippy --workspace --offline --all-targets >"$CLIPPY_LOG" 2>&1 || RC=$?
CLIPPY_ERR="$(grep -c '^error' "$CLIPPY_LOG" || true)"
CLIPPY_WARN="$(grep -c '^warning: ' "$CLIPPY_LOG" || true)"
if [ "$RC" -eq 0 ] && [ "$CLIPPY_ERR" -eq 0 ]; then
  ok "cargo clippy --workspace --offline --all-targets（0 error，$CLIPPY_WARN 条 warning）"
else
  bad "cargo clippy 失败（rc=$RC, error=$CLIPPY_ERR）"
  tail -30 "$CLIPPY_LOG"
fi

# ---------- 5. Android AAR / maven / POM / 摘要 ----------
if [ "$SKIP_ANDROID" -eq 1 ]; then
  echo
  echo "== 5/8 Android AAR / maven 核对（--skip-android，已跳过） =="
  echo "== 6/8 Android JVM 测试结果（--skip-android，已跳过） =="
  echo "== 7/8 发布集与校验单（--skip-android，已跳过） =="
else
  echo
  echo "== 5/8 Android AAR / maven / POM / 摘要核对 =="
  AAR="android/egmc/build/outputs/aar/egmc-release.aar"
  MVN_DIR="android/maven/com/elegantgeek/egmc/egmc/$VERSION"
  MVN_AAR="$MVN_DIR/egmc-$VERSION.aar"
  MVN_POM="$MVN_DIR/egmc-$VERSION.pom"
  MVN_META="android/maven/com/elegantgeek/egmc/egmc/maven-metadata.xml"

  zip_entry_exists() {
    local archive="$1" entry="$2"
    unzip -l "$archive" 2>/dev/null | awk -v e="$entry" 'NR>3 { if ($4 == e) found=1 } END { exit (found ? 0 : 1) }'
  }

  check_baseline() { # $1=file $2=exp_size $3=exp_sha $4=label
    local file="$1" exp_size="$2" exp_sha="$3" label="$4"
    local size sha
    size="$(stat -c '%s' "$file")"
    sha="$(sha256sum "$file" | awk '{print $1}')"
    [ "$size" = "$exp_size" ] || { bad "$label 大小 $size ≠ 基线 $exp_size"; return 1; }
    [ "$sha" = "$exp_sha" ] || { bad "$label sha256 $sha ≠ 基线 $exp_sha"; return 1; }
    ok "$label 大小 $size B / sha256 $sha 与基线一致"
  }

  check_so_meta() { # $1=so $2=label
    local so="$1" label="$2"
    local size sha symbols elf_class elf_type elf_machine
    size="$(stat -c '%s' "$so")"
    sha="$(sha256sum "$so" | awk '{print $1}')"
    [ "$size" = "$BASE_SO_SIZE" ] || { bad "$label .so 大小 $size ≠ 基线 $BASE_SO_SIZE"; return 1; }
    [ "$sha" = "$BASE_SO_SHA" ] || { bad "$label .so sha256 $sha ≠ 基线 $BASE_SO_SHA"; return 1; }
    elf_class="$(readelf -h "$so" | awk '/Class:/{print $2}')"
    elf_type="$(readelf -h "$so"  | awk '/Type:/{print $2}')"
    elf_machine="$(readelf -h "$so" | awk '/Machine:/{print $2}')"
    [ "$elf_class" = "ELF64" ]   || { bad "$label .so Class=$elf_class（期望 ELF64）"; return 1; }
    [ "$elf_machine" = "AArch64" ] || { bad "$label .so Machine=$elf_machine（期望 AArch64）"; return 1; }
    [ "$elf_type" = "DYN" ]      || { bad "$label .so Type=$elf_type（期望 DYN）"; return 1; }
    nm -D --defined-only "$so" | awk '{print $3}' | grep '^Java_com_elegantgeek_egmc_EgmcNative_' | LC_ALL=C sort > "$TMP_DIR/jni-actual.txt" || true
    cat > "$TMP_DIR/jni-expected.txt" <<'JNISYMS'
Java_com_elegantgeek_egmc_EgmcNative_nativeCallRaw
Java_com_elegantgeek_egmc_EgmcNative_nativeCallTool
Java_com_elegantgeek_egmc_EgmcNative_nativeCapabilities
Java_com_elegantgeek_egmc_EgmcNative_nativeClose
Java_com_elegantgeek_egmc_EgmcNative_nativeConnect
Java_com_elegantgeek_egmc_EgmcNative_nativeDestroy
Java_com_elegantgeek_egmc_EgmcNative_nativeGetPrompt
Java_com_elegantgeek_egmc_EgmcNative_nativeIsConnected
Java_com_elegantgeek_egmc_EgmcNative_nativeListPrompts
Java_com_elegantgeek_egmc_EgmcNative_nativeListResourceTemplates
Java_com_elegantgeek_egmc_EgmcNative_nativeListResources
Java_com_elegantgeek_egmc_EgmcNative_nativeListTools
Java_com_elegantgeek_egmc_EgmcNative_nativeNew
Java_com_elegantgeek_egmc_EgmcNative_nativePing
Java_com_elegantgeek_egmc_EgmcNative_nativeReadResource
Java_com_elegantgeek_egmc_EgmcNative_nativeServerInfo
Java_com_elegantgeek_egmc_EgmcNative_nativeSessionId
JNISYMS
    LC_ALL=C sort "$TMP_DIR/jni-expected.txt" -o "$TMP_DIR/jni-expected.txt"
    if diff -q "$TMP_DIR/jni-expected.txt" "$TMP_DIR/jni-actual.txt" >/dev/null 2>&1; then
      ok "$label .so：$size B，ELF64 / AArch64 / DYN，$BASE_JNI_SYMBOLS 个 JNI 符号与契约完全一致"
    else
      bad "$label .so JNI 符号集合与契约不一致：$(diff "$TMP_DIR/jni-expected.txt" "$TMP_DIR/jni-actual.txt" | head -6 | tr '\n' ' ')"
      return 1
    fi
  }

  extract_so() {
    unzip -o -j "$1" "$2" -d "$3" >/dev/null 2>&1
  }

  check_aar_classes() { # $1=classes.jar $2=label
    local jar="$1" label="$2" c missing=0
    unzip -Z1 "$jar" > "$TMP_DIR/classes.txt"
    for c in EgmcClient EgmcClient\$Builder EgmcException EgmcNative EgmcServerInfo EgmcCapabilities EgmcTool EgmcToolResult EgmcResource EgmcResourceTemplate EgmcResourceContent EgmcPrompt EgmcPromptResult; do
      if grep -qx "com/elegantgeek/egmc/$c.class" "$TMP_DIR/classes.txt"; then
        :
      else
        bad "$label classes.jar 缺公共类 $c"; missing=1
      fi
    done
    [ "$missing" -eq 0 ] && ok "$label classes.jar 含核心公共类型（EgmcClient/Builder/EgmcException/EgmcNative/全部模型类）"
    if grep -qE 'Egm[A-Z]|com/elegantgeek/egm/|ToolRegistry|Ecloud' "$TMP_DIR/classes.txt"; then
      bad "$label classes.jar 含非 EGMC 类型（不应混入 EGM / 业务类）"
    else
      ok "$label classes.jar 已收敛（无 EGM / 业务类混入）"
    fi
    if unzip -p "$jar" com/elegantgeek/egmc/EgmcClient.class 2>/dev/null | grep -aq "callRaw"; then
      ok "$label EgmcClient 含公共原始 JSON 入口 callRaw"
    else
      bad "$label EgmcClient 缺公共原始 JSON 入口 callRaw"
    fi
    if unzip -p "$jar" com/elegantgeek/egmc/EgmcClient.class 2>/dev/null | grep -aq "complete"; then
      ok "$label EgmcClient 含 complete 方法"
    else
      bad "$label EgmcClient 缺 complete 方法"
    fi
  }

  if [ -f "$AAR" ]; then
    ok "release AAR 存在: $AAR"
    zip_entry_exists "$AAR" "classes.jar" \
      && ok "AAR 含 classes.jar" || bad "AAR 缺 classes.jar"
    zip_entry_exists "$AAR" "jni/arm64-v8a/libegmc_jni.so" \
      && ok "AAR 含 jni/arm64-v8a/libegmc_jni.so" || bad "AAR 缺 arm64-v8a libegmc_jni.so"
    if unzip -p "$AAR" AndroidManifest.xml 2>/dev/null | grep -q 'android.permission.INTERNET'; then
      ok "AAR 清单合并 INTERNET 权限"
    else
      bad "AAR 清单缺 INTERNET 权限"
    fi
    if unzip -p "$AAR" proguard.txt 2>/dev/null | grep -q 'EgmcNative'; then
      ok "AAR 内置 consumer ProGuard 规则（保留 EgmcNative）"
    else
      bad "AAR 缺 consumer ProGuard 规则"
    fi
    check_baseline "$AAR" "$BASE_AAR_SIZE" "$BASE_AAR_SHA" "release AAR"
    if unzip -p "$AAR" classes.jar > "$TMP_DIR/aar-classes.jar" 2>/dev/null; then
      check_aar_classes "$TMP_DIR/aar-classes.jar" "AAR"
    else
      bad "无法读取 AAR classes.jar"
    fi
    extract_so "$AAR" "jni/arm64-v8a/libegmc_jni.so" "$TMP_DIR/aar-so"
    check_so_meta "$TMP_DIR/aar-so/libegmc_jni.so" "AAR"
  else
    bad "release AAR 缺失: $AAR"
  fi

  if [ -f "$MVN_AAR" ]; then
    ok "maven AAR 存在: $MVN_AAR"
    zip_entry_exists "$MVN_AAR" "classes.jar" \
      && ok "maven AAR 含 classes.jar" || bad "maven AAR 缺 classes.jar"
    zip_entry_exists "$MVN_AAR" "jni/arm64-v8a/libegmc_jni.so" \
      && ok "maven AAR 含 arm64-v8a libegmc_jni.so" || bad "maven AAR 缺 arm64-v8a libegmc_jni.so"
    check_baseline "$MVN_AAR" "$BASE_AAR_SIZE" "$BASE_AAR_SHA" "maven AAR"
    if [ -f "$AAR" ]; then
      AAR_SUM=$(sha256sum "$AAR" | awk '{print $1}')
      MVN_SUM=$(sha256sum "$MVN_AAR" | awk '{print $1}')
      [ "$AAR_SUM" = "$MVN_SUM" ] && ok "maven AAR 与 release AAR 摘要一致" || bad "maven AAR 与 release AAR 摘要不一致"
    fi
    if unzip -p "$MVN_AAR" classes.jar > "$TMP_DIR/mvn-classes.jar" 2>/dev/null; then
      check_aar_classes "$TMP_DIR/mvn-classes.jar" "maven AAR"
    else
      bad "无法读取 maven AAR classes.jar"
    fi
    extract_so "$MVN_AAR" "jni/arm64-v8a/libegmc_jni.so" "$TMP_DIR/mvn-so"
    check_so_meta "$TMP_DIR/mvn-so/libegmc_jni.so" "maven AAR"
  else
    bad "maven AAR 缺失: $MVN_AAR"
  fi

  if [ -f "$MVN_POM" ]; then
    ok "maven POM 存在: $MVN_POM"
    check_baseline "$MVN_POM" "$BASE_POM_SIZE" "$BASE_POM_SHA" "maven POM"
    grep -q '<groupId>com.elegantgeek.egmc</groupId>' "$MVN_POM" \
      && grep -q '<artifactId>egmc</artifactId>' "$MVN_POM" \
      && grep -q "<version>$VERSION</version>" "$MVN_POM" \
      && ok "POM 坐标 com.elegantgeek.egmc:egmc:$VERSION" \
      || bad "POM 坐标不符（期望 com.elegantgeek.egmc:egmc:$VERSION）"
    blk="$(dep_block kotlin-stdlib "$MVN_POM")"
    if [ -n "$blk" ] && echo "$blk" | grep -q '<version>2.4.20</version>' && echo "$blk" | grep -q '<scope>api</scope>'; then
      ok "POM 依赖 kotlin-stdlib 2.4.20（api scope）"
    else
      bad "POM 依赖 kotlin-stdlib 版本或 api scope 绑定不符"
    fi
    grep -q '<name>Apache-2.0</name>' "$MVN_POM" \
      && ok "POM license Apache-2.0" || bad "POM license 非 Apache-2.0"
  else
    bad "maven POM 缺失: $MVN_POM"
  fi

  if [ -f "$MVN_META" ]; then
    if grep -q "<latest>$VERSION</latest>" "$MVN_META" \
      && grep -q "<release>$VERSION</release>" "$MVN_META" \
      && grep -q "<version>$VERSION</version>" "$MVN_META"; then
      ok "maven-metadata latest/release/versions 含 $VERSION"
    else
      bad "maven-metadata 未指向 $VERSION"
    fi
  else
    bad "maven-metadata.xml 缺失"
  fi

  EXTRA_MVN="$(find android/maven/com/elegantgeek/egmc/egmc -mindepth 1 -maxdepth 1 -type d ! -name "$VERSION" -printf '%f ' 2>/dev/null || true)"
  if [ -z "$EXTRA_MVN" ]; then
    ok "maven 目录仅含当前版本 $VERSION（无历史版本残留）"
  else
    bad "maven 目录含历史版本残留: ${EXTRA_MVN:-存在多余版本目录}"
  fi
  if [ -f "$MVN_META" ] && [ "$(grep -c '<version>' "$MVN_META" || true)" -eq 1 ]; then
    ok "maven-metadata versions 仅含当前版本 $VERSION"
  else
    bad "maven-metadata versions 含历史版本或缺失"
  fi

  verify_checksum_file() { # $1=file $2=sumfile $3=algo $4=label
    local file="$1" sumfile="$2" algo="$3" label="$4"
    [ -f "$sumfile" ] || { bad "$label 缺校验和文件 $(basename "$sumfile")"; return 1; }
    local expect actual
    expect="$(tr -d ' \r\n\t' < "$sumfile")"
    actual="$(openssl dgst -"$algo" "$file" | awk '{print $NF}')"
    [ "$expect" = "$actual" ] && ok "$label $algo 校验和一致" \
      || bad "$label $algo 校验和不一致（文件 $expect，复算 $actual）"
  }
  for art in aar pom; do
    case "$art" in
      aar) src="$MVN_AAR"; base="egmc-$VERSION.aar" ;;
      pom) src="$MVN_POM"; base="egmc-$VERSION.pom" ;;
    esac
    [ -f "$src" ] || continue
    verify_checksum_file "$src" "$MVN_DIR/$base.md5"     md5     "$base"
    verify_checksum_file "$src" "$MVN_DIR/$base.sha1"    sha1    "$base"
    verify_checksum_file "$src" "$MVN_DIR/$base.sha256"  sha256  "$base"
    verify_checksum_file "$src" "$MVN_DIR/$base.sha512"  sha512  "$base"
  done

  # ---------- 6. Android JVM 测试结果 ----------
  echo
  echo "== 6/8 Android JVM 测试结果（JUnit XML） =="
  JVM_DIR="android/egmc/build/test-results/testDebugUnitTest"
  JVM_XMLS=("$JVM_DIR"/TEST-*.xml)
  if [ ! -f "${JVM_XMLS[0]}" ]; then
    bad "未找到 JVM 测试结果: $JVM_DIR/TEST-*.xml"
  else
    JVM_SUMMARY="$(python3 - "${JVM_XMLS[@]}" <<'PYJVM'
import re, sys
tests = failures = errors = skipped = suites = 0
for path in sys.argv[1:]:
    head = open(path, encoding="utf-8", errors="replace").read(4096)
    m = re.search(r'<testsuite\b[^>]*\btests="(\d+)"[^>]*\bskipped="(\d+)"[^>]*\bfailures="(\d+)"[^>]*\berrors="(\d+)"', head)
    if not m:
        m = re.search(r'<testsuite\b[^>]*\btests="(\d+)"[^>]*\bfailures="(\d+)"[^>]*\berrors="(\d+)"', head)
        if m:
            tests += int(m.group(1)); failures += int(m.group(2)); errors += int(m.group(3)); suites += 1
        continue
    tests += int(m.group(1)); skipped += int(m.group(2)); failures += int(m.group(3)); errors += int(m.group(4)); suites += 1
print(f"JVM_TESTS={tests} JVM_FAIL={failures} JVM_ERR={errors} JVM_SKIP={skipped} JVM_SUITES={suites}")
PYJVM
)"
    eval "$JVM_SUMMARY"
    echo "  解析：suites=$JVM_SUITES，tests=$JVM_TESTS，failures=$JVM_FAIL，errors=$JVM_ERR，skipped=$JVM_SKIP"
    if [ "$JVM_SUITES" -ge "$BASE_JVM_SUITES_MIN" ] && [ "$JVM_TESTS" -ge "$BASE_JVM_TESTS_MIN" ] && [ "$JVM_FAIL" -eq 0 ] && [ "$JVM_ERR" -eq 0 ]; then
      ok "JVM 测试：$JVM_TESTS 例 ≥ $BASE_JVM_TESTS_MIN，failures=0，errors=0"
    else
      bad "JVM 测试未达标（tests=$JVM_TESTS < $BASE_JVM_TESTS_MIN 或有失败/错误）"
    fi
    if [ -f "$JVM_DIR/TEST-com.elegantgeek.egmc.JvmSmokeTest.xml" ] \
      && grep -q '\[smoke\] PASS' "$JVM_DIR/TEST-com.elegantgeek.egmc.JvmSmokeTest.xml"; then
      ok "JvmSmokeTest 记录 [smoke] PASS"
    else
      bad "JvmSmokeTest 缺少 [smoke] PASS 标记"
    fi
  fi

  # ---------- 7. 发布集与校验单 ----------
  echo
  echo "== 7/8 发布集与校验单 =="
  DIST="$ROOT/dist"
  DIST_AAR="$DIST/EGMC-$VERSION.aar"
  DIST_MZIP="$DIST/EGMC-$VERSION-maven.zip"
  DIST_SRC="$DIST/EGMC-$VERSION-src.tar.gz"
  DIST_NOTE="$DIST/EGMC-CHANGELOG-v$VERSION.md"
  DIST_SUMS="$DIST/EGMC-SHA256SUMS-v$VERSION.txt"
  EXPECTED="EGMC-$VERSION.aar EGMC-$VERSION-maven.zip EGMC-$VERSION-src.tar.gz EGMC-CHANGELOG-v$VERSION.md EGMC-SHA256SUMS-v$VERSION.txt"
  if [ ! -d "$DIST" ]; then
    bad "发布目录缺失: $DIST（先执行 bash scripts/package-release.sh）"
  else
    ACTUAL="$(cd "$DIST" && ls -1 | sort | tr '\n' ' ' | sed 's/ $//')"
    EXPECTED_SORTED="$(printf '%s\n' $EXPECTED | sort | tr '\n' ' ' | sed 's/ $//')"
    if [ "$ACTUAL" = "$EXPECTED_SORTED" ]; then
      ok "dist 恰好包含 5 件纯 SDK 发布资产"
    else
      bad "dist 文件集不符（期望: $EXPECTED_SORTED；实际: $ACTUAL）"
    fi
    if [ -f "$DIST_SUMS" ] && (cd "$DIST" && sha256sum -c "EGMC-SHA256SUMS-v$VERSION.txt" >/dev/null 2>&1); then
      ok "EGMC-SHA256SUMS-v$VERSION.txt 校验全部通过"
    else
      bad "SHA-256 校验单校验失败"
    fi
    if [ -f "$DIST_AAR" ] && [ -f "$AAR" ]; then
      D_SUM=$(sha256sum "$DIST_AAR" | awk '{print $1}')
      A_SUM=$(sha256sum "$AAR" | awk '{print $1}')
      [ "$D_SUM" = "$A_SUM" ] && ok "dist AAR 与 release AAR 摘要一致" || bad "dist AAR 与 release AAR 不一致"
    else
      bad "dist AAR 缺失"
    fi
    if [ -f "$DIST_MZIP" ]; then
      MZ_OK=1
      for e in "com/elegantgeek/egmc/egmc/$VERSION/egmc-$VERSION.aar" \
               "com/elegantgeek/egmc/egmc/$VERSION/egmc-$VERSION.pom" \
               "com/elegantgeek/egmc/egmc/$VERSION/egmc-$VERSION.aar.sha256" \
               "com/elegantgeek/egmc/egmc/$VERSION/egmc-$VERSION.pom.sha256" \
               "com/elegantgeek/egmc/egmc/maven-metadata.xml"; do
        zip_entry_exists "$DIST_MZIP" "$e" || { bad "maven zip 缺条目: $e"; MZ_OK=0; }
      done
      [ "$MZ_OK" -eq 1 ] && ok "maven zip 含 $VERSION AAR/POM/校验和与 metadata"
      if unzip -tq "$DIST_MZIP" >/dev/null 2>&1; then ok "maven zip 完整性通过"; else bad "maven zip 损坏"; fi
    else
      bad "maven zip 缺失"
    fi
    if [ -f "$DIST_SRC" ]; then
      tar -tzf "$DIST_SRC" > "$TMP_DIR/dist-src-list.txt"
      if grep -v '^EGMC/' "$TMP_DIR/dist-src-list.txt" | grep -q .; then
        bad "源码包存在非 EGMC/ 顶层条目"
      else
        ok "源码包单一根 EGMC/ 正确"
      fi
      if grep -Eq 'EGMC/(RELEASE\.md|\.egr-cloud\.json)$|EGMC/(\.git|target|dist)/|EGMC/android/(\.gradle|\.kotlin|build)/|EGMC/android/egmc/build/' "$TMP_DIR/dist-src-list.txt"; then
        bad "源码包含私有材料或构建产物"
      else
        ok "源码包无私有材料 / 构建产物"
      fi
      for need in 'EGMC/README\.md$' 'EGMC/CHANGELOG\.md$' 'EGMC/Cargo\.toml$' 'EGMC/skills/egmc/SKILL\.md$' 'EGMC/skills/egmc/egmc\.py$' 'EGMC/android/egmc/src/main/jniLibs/arm64-v8a/libegmc_jni\.so$'; do
        grep -Eq "$need" "$TMP_DIR/dist-src-list.txt" || bad "源码包缺必要文件: $need"
      done
      ok "源码包关键文件清单检查完成"
    else
      bad "源码包缺失"
    fi
    if [ -f "$DIST_NOTE" ] && grep -q "EGMC $VERSION 发布说明" "$DIST_NOTE"; then
      ok "发布说明 EGMC-CHANGELOG-v$VERSION.md 存在"
    else
      bad "发布说明缺失或格式不符"
    fi
  fi
fi

# ---------- 9. 文档 / 版本 / skill ----------
echo
echo "== 8/8 文档 / 版本 / skill 双副本一致性 =="
REQUIRED_DOCS=(
  README.md CHANGELOG.md
  docs/SPEC.md docs/CORE-API.md docs/ANDROID-API.md docs/TRANSPORT.md
  egmc-core/README.md egmc-host/README.md egmc-jni/README.md
  android/egmc/README.md skills/egmc/SKILL.md
)
missing_docs=0
for f in "${REQUIRED_DOCS[@]}"; do
  if [ ! -f "$f" ]; then bad "缺少必需文档: $f"; missing_docs=1; fi
done
[ "$missing_docs" -eq 0 ] && ok "必需文档清单齐全（${#REQUIRED_DOCS[@]} 个）"

LEGACY_RE='mcp-link|MCP[ -]Link|MT-MCP|MT MCP|MT 管理器|docs/evidence|docs/review|interop/|EgmServer|ToolRegistry|RELEASE\.md|\.egr-cloud\.json|ENV-REPORT|SKILL-DEV|ACCEPTANCE\.md|REVIEW\.md'
LEGACY_HITS="$(grep -rnE "$LEGACY_RE" \
  README.md docs/*.md egmc-core/README.md egmc-host/README.md egmc-jni/README.md \
  android/egmc/README.md skills/egmc/SKILL.md 2>/dev/null || true)"
if [ -z "$LEGACY_HITS" ]; then
  ok "对外文档 / skill 无外部连接器引用与非 EGMC 项目残留"
else
  bad "对外文档 / skill 仍含外部连接器引用或历史项目残留："
  echo "$LEGACY_HITS" | head -20
fi

if grep -q "^version = \"$VERSION\"" Cargo.toml \
  && grep -q "version = \"$VERSION\"" android/egmc/build.gradle.kts \
  && grep -q "V$SKILL_VERSION" skills/egmc/SKILL.md \
  && grep -q "version: \"$SKILL_VERSION\"" skills/egmc/SKILL.md \
  && grep -q "CLI_VERSION = \"$SKILL_VERSION\"" skills/egmc/egmc.py \
  && grep -q "V$SKILL_VERSION" README.md \
  && grep -q "V$SKILL_VERSION" CHANGELOG.md \
  && grep -q "## $VERSION" CHANGELOG.md; then
  ok "版本口径一致：workspace / AAR $VERSION、skill V$SKILL_VERSION、CLI $SKILL_VERSION、README/CHANGELOG"
else
  bad "版本口径不一致（期望 workspace/AAR $VERSION、skill V$SKILL_VERSION、CLI $SKILL_VERSION、README/CHANGELOG 同步）"
fi

LINK_OUT="$(python3 - <<'PYLINK'
import pathlib, re
root = pathlib.Path('.')
files = [root/'README.md', root/'CHANGELOG.md', *root.glob('docs/*.md'), *root.glob('egmc-*/README.md'),
         root/'android/egmc/README.md']
bad = []
for f in files:
    txt = f.read_text(encoding='utf-8')
    for m in re.finditer(r'\[[^\]]*\]\(([^)]+)\)', txt):
        t = m.group(1).split('#')[0].strip()
        if not t or t.startswith(('http://', 'https://', 'mailto:')):
            continue
        if not (f.parent / t).resolve().exists():
            bad.append(f"{f}: {t}")
print("\n".join(bad))
PYLINK
)"
if [ -z "$LINK_OUT" ]; then
  ok "Markdown 相对链接全部有效"
else
  bad "Markdown 存在坏链："
  echo "$LINK_OUT" | head -10
fi

REPO_SKILL="skills/egmc/SKILL.md"
USER_SKILL="${EGMC_USER_SKILL:-${HOME:-}/.doubao/agent_mode/workspace/.user_skills/egmc/SKILL.md}"
if [ -f "$USER_SKILL" ]; then
  if cmp -s "$REPO_SKILL" "$USER_SKILL"; then
    ok "skill 双副本字节一致（$(wc -c < "$REPO_SKILL") B，sha256 $(sha256sum "$REPO_SKILL" | awk '{print $1}')）"
  else
    bad "skill 双副本不一致: $REPO_SKILL vs $USER_SKILL"
  fi
  REPO_CLI="skills/egmc/egmc.py"
  USER_CLI="$(dirname "$USER_SKILL")/egmc.py"
  if [ -f "$REPO_CLI" ] && [ -f "$USER_CLI" ] && cmp -s "$REPO_CLI" "$USER_CLI"; then
    ok "skill CLI 双副本字节一致（$(wc -c < "$REPO_CLI") B，sha256 $(sha256sum "$REPO_CLI" | awk '{print $1}')）"
  else
    bad "skill CLI 缺失或双副本不一致: $REPO_CLI vs $USER_CLI"
  fi
else
  warn "外部 skill 副本不存在（$USER_SKILL），仅校验仓库内副本"
fi

if command -v egs-lint >/dev/null 2>&1; then
  if run egs-lint skills/egmc >/dev/null 2>&1; then
    ok "egs-lint skills/egmc PASS"
  else
    bad "egs-lint skills/egmc 未通过"
  fi
else
  warn "未找到 egs-lint，跳过 skill 机械检查"
fi

CLI_PY="$ROOT/skills/egmc/egmc.py"
if [ "$(python3 "$CLI_PY" version 2>/dev/null)" = "EGMC CLI $SKILL_VERSION" ]; then
  ok "CLI version 输出 EGMC CLI $SKILL_VERSION"
else
  bad "CLI version 输出不符（期望 EGMC CLI $SKILL_VERSION）"
fi
if python3 "$CLI_PY" info --repo "$ROOT" --json > "$TMP_DIR/cli-info.json" 2>/dev/null \
  && python3 - "$TMP_DIR/cli-info.json" "$VERSION" "$SKILL_VERSION" <<'PYINFO'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["sdk_version"] == sys.argv[2], d
assert d["skill_version"] == sys.argv[3], d
assert d["cli_version"] == sys.argv[3], d
assert d["android_coord"] == f"com.elegantgeek.egmc:egmc:{sys.argv[2]}", d
PYINFO
then
  ok "CLI info --json 版本/坐标一致"
else
  bad "CLI info --json 版本或坐标不一致"
fi
if printf '%s' '{"url":"http://127.0.0.1:8080/mcp","bearerToken":"tok","headers":{"X-A":"1"},"timeoutMs":5000,"maxResponseBytes":1024}' \
  | python3 "$CLI_PY" validate-config - --json > /dev/null 2>&1; then
  ok "CLI validate-config 接受合法配置"
else
  bad "CLI validate-config 误拒合法配置"
fi
if printf '%s' '{"url":"http://0.0.0.0:8080/mcp"}' | python3 "$CLI_PY" validate-config - > /dev/null 2>&1; then
  bad "CLI validate-config 未拒绝通配符主机 0.0.0.0"
else
  ok "CLI validate-config 拒绝非法配置（0.0.0.0）"
fi

# ---------- 汇总 ----------
echo
echo "=========================================================="
echo " 汇总: PASS=$PASS  FAIL=$FAIL  WARN=$WARN"
echo "=========================================================="
[ "$FAIL" -eq 0 ] && exit 0 || exit 1