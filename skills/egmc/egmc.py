#!/usr/bin/env python3
"""EGMC CLI — EGMC SDK skill companion CLI (python3 stdlib only).

把固定事实、构建/验收、连接探针与配置校验程序化；skill 只保留职责边界、流程、坑表与红线。

子命令：
  info [--json]                 输出 SDK / skill 版本、Maven 坐标、dist 产物、文档路径
  preflight [--json]            核对仓库结构、版本口径、JDK/Android 环境与 dist 摘要
  verify [--skip-android]       转调 scripts/verify.sh
  build-rust                    转调 android/build-rust.sh
  build-android                 转调 android/gradlew 的 JVM 测试 / AAR / 本地 maven 任务
  package                       转调 scripts/package-release.sh
  probe <url> [--token T] [--header K:V]... [--call-tool NAME --args JSON]
                                独立连接探针（复用 Rust egmc-probe 二进制，与 SDK 同一套协议实现）
  validate-config FILE|- [--json]  校验 EGMC 客户端配置 JSON（url / headers / token / 超时 / 上限）
  version                       输出 CLI 版本

退出码：0 通过/成功 · 1 校验失败/探针连接失败 · 2 用法错误或找不到 EGMC 仓库
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

CLI_VERSION = "1.0.2"

ROOT_MARKERS = ("Cargo.toml", "android/egmc/build.gradle.kts", "skills/egmc/SKILL.md")
DOC_FILES = (
    "README.md",
    "CHANGELOG.md",
    "docs/SPEC.md",
    "docs/CORE-API.md",
    "docs/ANDROID-API.md",
    "docs/TRANSPORT.md",
    "egmc-core/README.md",
    "egmc-host/README.md",
    "egmc-jni/README.md",
    "android/egmc/README.md",
)
REQUIRED_FILES = (
    "Cargo.toml",
    "android/egmc/build.gradle.kts",
    "android/egmc/src/main/kotlin/com/elegantgeek/egmc/EgmcClient.kt",
    "android/egmc/src/main/kotlin/com/elegantgeek/egmc/EgmcNative.kt",
    "egmc-core/src/client.rs",
    "egmc-host/src/http.rs",
    "egmc-jni/src/lib.rs",
    "skills/egmc/SKILL.md",
    "skills/egmc/egmc.py",
    "scripts/verify.sh",
    "scripts/package-release.sh",
) + DOC_FILES

RESERVED_HEADERS = {
    "content-type",
    "accept",
    "authorization",
    "mcp-session-id",
    "mcp-protocol-version",
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "proxy-authorization",
}
HEADER_TOKEN_CHARS = set("!#$%&'*+-.^_`|~0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ")
ALLOWED_CONFIG_KEYS = {
    "url",
    "bearerToken",
    "bearer_token",
    "headers",
    "timeoutMs",
    "timeout_ms",
    "maxResponseBytes",
    "max_response_bytes",
}
DEFAULT_TIMEOUT_MS = 30000
DEFAULT_MAX_RESPONSE_BYTES = 4 * 1024 * 1024
MAX_TIMEOUT_MS = 600000
MAX_RESPONSE_BYTES_LIMIT = 256 * 1024 * 1024


def fail(msg, code=1):
    print(msg, file=sys.stderr)
    return code


def read_text(path):
    return path.read_text(encoding="utf-8")


def find_repo(explicit=None):
    candidates = []
    if explicit:
        candidates.append(explicit)
    if os.environ.get("EGMC_ROOT"):
        candidates.append(os.environ["EGMC_ROOT"])
    cwd = Path.cwd()
    candidates.extend([cwd, *cwd.parents])
    seen = set()
    for cand in candidates:
        p = Path(cand).expanduser().resolve()
        if p in seen:
            continue
        seen.add(p)
        if all((p / m).exists() for m in ROOT_MARKERS):
            return p
    return None


def require_repo(args):
    repo = find_repo(args.repo)
    if not repo:
        fail("找不到 EGMC 仓库；请在仓库内执行或传 --repo / EGMC_ROOT", 2)
        return None
    return repo


def parse_versions(repo):
    cargo_text = read_text(repo / "Cargo.toml") if (repo / "Cargo.toml").is_file() else ""
    m = re.search(r'(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"', cargo_text)
    cargo_ver = m.group(1) if m else None
    gradle_text = read_text(repo / "android/egmc/build.gradle.kts") if (repo / "android/egmc/build.gradle.kts").is_file() else ""
    m = re.search(r'^\s*version\s*=\s*"([^"]+)"', gradle_text, re.M)
    gradle_ver = m.group(1) if m else None
    jni_text = read_text(repo / "egmc-jni/Cargo.toml") if (repo / "egmc-jni/Cargo.toml").is_file() else ""
    jni_has_version = bool(cargo_ver and "version.workspace = true" in jni_text)
    server_hint = read_text(repo / "egmc-core/Cargo.toml") if (repo / "egmc-core/Cargo.toml").is_file() else ""
    core_dep_ok = bool(cargo_ver and f'version = "{cargo_ver}"' in server_hint)
    jni_core_dep_ok = bool(
        cargo_ver
        and re.search(
            r'egmc-core\s*=\s*\{[^}]*version\s*=\s*"' + re.escape(cargo_ver) + r'"', jni_text
        )
    )
    skill_text = read_text(repo / "skills/egmc/SKILL.md") if (repo / "skills/egmc/SKILL.md").is_file() else ""
    m = re.search(r'(?m)^\s{2}version:\s*"([^"]+)"', skill_text)
    skill_ver = m.group(1) if m else None
    desc = re.search(r'(?m)^description:\s*"(.*)"', skill_text)
    desc_v = None
    if desc:
        dm = re.search(r'V([0-9]+(?:\.[0-9]+)*)', desc.group(1))
        desc_v = dm.group(1) if dm else None
    return {
        "cargo": cargo_ver,
        "gradle": gradle_ver,
        "gradle_matches": bool(cargo_ver and gradle_ver and cargo_ver == gradle_ver),
        "jni_workspace_version": jni_has_version,
        "core_dep_version_ok": core_dep_ok,
        "jni_core_dep_version_ok": jni_core_dep_ok,
        "skill": skill_ver,
        "skill_description": desc_v,
        "cli": CLI_VERSION,
    }


def cmd_version(_args):
    print(f"EGMC CLI {CLI_VERSION}")
    return 0


def cmd_info(args):
    repo = find_repo(args.repo)
    if not repo:
        return fail("找不到 EGMC 仓库；请在仓库内执行或传 --repo / EGMC_ROOT", 2)
    v = parse_versions(repo)
    sdk = v["cargo"] or "unknown"
    skill = v["skill"] or "unknown"
    dist = repo / "dist"
    artifacts = sorted(p.name for p in dist.glob("EGMC-*") if p.is_file()) if dist.is_dir() else []
    data = {
        "repo": str(repo),
        "sdk_version": sdk,
        "skill_version": skill,
        "cli_version": CLI_VERSION,
        "android_coord": f"com.elegantgeek.egmc:egmc:{sdk}",
        "artifacts": artifacts,
        "docs": list(DOC_FILES),
        "cli": str(Path(__file__).resolve()),
    }
    if args.json:
        print(json.dumps(data, ensure_ascii=False, indent=2))
    else:
        print(f"EGMC repo: {repo}")
        print(f"SDK: {sdk}  ({data['android_coord']})")
        print(f"skill: V{skill}  cli: {CLI_VERSION}")
        print("artifacts: " + (", ".join(artifacts) if artifacts else "(dist/ 未生成)"))
        print("docs: " + ", ".join(DOC_FILES))
        print(f"cli path: {data['cli']}")
    return 0


def detect_java_major():
    java_home = os.environ.get("JAVA_HOME")
    java = None
    if java_home:
        cand = Path(java_home) / "bin/java"
        if cand.is_file():
            java = str(cand)
    if java is None:
        java = shutil.which("java")
    if not java:
        return None
    try:
        proc = subprocess.run([java, "-version"], capture_output=True, text=True, timeout=5)
    except Exception:
        return None
    text = (proc.stderr or "") + (proc.stdout or "")
    m = re.search(r'version\s+"(\d+)(?:\.(\d+))?', text)
    if not m:
        return None
    major = int(m.group(1))
    if major == 1 and m.group(2):
        major = int(m.group(2))
    return major


def cmd_preflight(args):
    repo = find_repo(args.repo)
    if not repo:
        return fail("找不到 EGMC 仓库；请在仓库内执行或传 --repo / EGMC_ROOT", 2)
    issues = []
    warnings = []
    for f in REQUIRED_FILES:
        if not (repo / f).is_file():
            issues.append(f"缺少文件: {f}")
    v = parse_versions(repo)
    cargo = v["cargo"]
    gradle = v["gradle"]
    skill = v["skill"]
    if not cargo:
        issues.append("无法解析 Cargo.toml [workspace.package].version")
    if cargo and not gradle:
        issues.append("无法解析 android/egmc/build.gradle.kts version")
    if cargo and gradle and not v["gradle_matches"]:
        issues.append(f"版本不一致: Cargo={cargo} Gradle={gradle}")
    if not v["jni_workspace_version"]:
        issues.append("egmc-jni/Cargo.toml 未使用 version.workspace = true")
    if not v["core_dep_version_ok"]:
        issues.append("egmc-core/Cargo.toml 的 egmc-host 依赖版本与 workspace 不一致")
    if not v["jni_core_dep_version_ok"]:
        issues.append("egmc-jni/Cargo.toml 的 egmc-core 依赖版本与 workspace 不一致")
    if not skill:
        issues.append("无法解析 skills/egmc/SKILL.md metadata.version")
    if skill and v["skill_description"] != skill:
        issues.append(f"skill description 版本 V{v['skill_description']} != metadata.version {skill}")
    if cargo:
        readme = read_text(repo / "README.md") if (repo / "README.md").is_file() else ""
        changelog = read_text(repo / "CHANGELOG.md") if (repo / "CHANGELOG.md").is_file() else ""
        if cargo not in readme:
            issues.append(f"README.md 未出现 SDK 版本 {cargo}")
        if skill and f"V{skill}" not in readme:
            issues.append(f"README.md 未出现 skill 版本 V{skill}")
        if f"## {cargo}" not in changelog:
            issues.append(f"CHANGELOG.md 未出现 ## {cargo}")
        if skill and f"V{skill}" not in changelog:
            issues.append(f"CHANGELOG.md 未出现 skill 版本 V{skill}")
    dist = repo / "dist"
    if dist.is_dir() and cargo:
        sums = dist / f"EGMC-SHA256SUMS-v{cargo}.txt"
        if not sums.is_file():
            issues.append(f"dist/ 缺少 {sums.name}")
        else:
            for line in sums.read_text(encoding="utf-8").splitlines():
                parts = line.split()
                if len(parts) != 2:
                    continue
                expected, name = parts
                p = dist / name
                if not p.is_file():
                    issues.append(f"dist 缺少资产: {name}")
                    continue
                got = hashlib.sha256(p.read_bytes()).hexdigest()
                if got != expected:
                    issues.append(f"dist 校验失败: {name}")
        for name in (
            f"EGMC-{cargo}.aar",
            f"EGMC-{cargo}-maven.zip",
            f"EGMC-{cargo}-src.tar.gz",
            f"EGMC-CHANGELOG-v{cargo}.md",
            f"EGMC-SHA256SUMS-v{cargo}.txt",
        ):
            if not (dist / name).is_file():
                issues.append(f"dist 缺发布集资产: {name}")
    else:
        warnings.append("dist/ 未生成（打包前可忽略）")
    for tool in ("bash", "python3"):
        if not any((Path(p) / tool).exists() for p in os.environ.get("PATH", "").split(os.pathsep) if p):
            warnings.append(f"PATH 未找到 {tool}")
    java_major = detect_java_major()
    if java_major is None:
        warnings.append("未检测到 JAVA_HOME / java（仅 Android 构建需要）")
    elif java_major < 17:
        warnings.append(
            f"当前 Java 版本 {java_major} < 17（Android Gradle 构建需 JDK 17+；请设置 JAVA_HOME 指向 JDK 17+）"
        )
    if not any(os.environ.get(k) for k in ("ANDROID_HOME", "ANDROID_SDK_ROOT", "ANDROID_NDK_HOME", "ANDROID_NDK_ROOT")) and not (repo / "android/local.properties").is_file():
        warnings.append("未检测到 ANDROID_HOME/ANDROID_SDK_ROOT/ANDROID_NDK_HOME 或 android/local.properties（仅 Android 构建需要）")
    if not shutil.which("cargo") and not (Path.home() / ".cargo/bin/cargo").exists():
        warnings.append("未找到 cargo（Rust 构建需要）")
    data = {
        "repo": str(repo),
        "ok": not issues,
        "issues": issues,
        "warnings": warnings,
        "sdk_version": cargo,
        "gradle_version": gradle,
        "skill_version": skill,
        "cli_version": CLI_VERSION,
    }
    if args.json:
        print(json.dumps(data, ensure_ascii=False, indent=2))
    else:
        if issues:
            for x in issues:
                print(f"FAIL: {x}")
        else:
            print(f"OK: EGMC repo={repo} sdk={cargo} skill=V{skill} cli={CLI_VERSION}")
        for x in warnings:
            print(f"WARN: {x}")
    return 0 if not issues else 1


def run_subprocess(repo, cmd, cwd=None, env=None):
    full_env = os.environ.copy()
    cargo_bin = str(Path.home() / ".cargo/bin")
    if cargo_bin not in full_env.get("PATH", "").split(os.pathsep):
        full_env["PATH"] = cargo_bin + os.pathsep + full_env.get("PATH", "")
    if env:
        full_env.update(env)
    proc = subprocess.run(cmd, cwd=str(cwd or repo), env=full_env)
    return proc.returncode


def cmd_verify(args):
    repo = require_repo(args)
    if not repo:
        return 2
    cmd = ["bash", "scripts/verify.sh"]
    if args.skip_android:
        cmd.append("--skip-android")
    return run_subprocess(repo, cmd)


def cmd_package(args):
    repo = require_repo(args)
    if not repo:
        return 2
    return run_subprocess(repo, ["bash", "scripts/package-release.sh"])


def cmd_build_rust(args):
    repo = require_repo(args)
    if not repo:
        return 2
    env = {}
    if args.abi:
        env["ABIS"] = args.abi
    return run_subprocess(repo, ["bash", "build-rust.sh"], cwd=repo / "android", env=env)


def cmd_build_android(args):
    repo = require_repo(args)
    if not repo:
        return 2
    return run_subprocess(
        repo,
        [
            "./gradlew",
            ":egmc:testDebugUnitTest",
            ":egmc:assembleRelease",
            ":egmc:publishReleasePublicationToMavenRepository",
            "--offline",
            "--no-build-cache",
        ],
        cwd=repo / "android",
    )


def find_probe_binary(repo):
    override = os.environ.get("EGMC_PROBE_BIN")
    if override:
        p = Path(override)
        return p if p.is_file() else None
    for rel in ("target/debug/egmc-probe", "target/release/egmc-probe"):
        p = repo / rel
        if p.is_file():
            return p
    return None


def probe_is_stale(repo, probe):
    try:
        built = probe.stat().st_mtime
    except OSError:
        return True
    inputs = [repo / "Cargo.toml", repo / "egmc-core/Cargo.toml", repo / "egmc-host/Cargo.toml"]
    for sub in ("egmc-core/src", "egmc-host/src"):
        d = repo / sub
        if d.is_dir():
            inputs.extend(x for x in d.rglob("*") if x.is_file())
    for p in inputs:
        try:
            if p.stat().st_mtime > built:
                return True
        except OSError:
            continue
    return False


def cmd_probe(args):
    repo = require_repo(args)
    if not repo:
        return 2
    if args.args is not None and not args.call_tool:
        return fail("用法错误: --args 需要与 --call-tool 搭配使用", 2)
    if os.environ.get("EGMC_PROBE_BIN") and find_probe_binary(repo) is None:
        return fail(f"EGMC_PROBE_BIN 指向的文件不存在: {os.environ.get('EGMC_PROBE_BIN')}", 1)
    probe = find_probe_binary(repo)
    need_build = probe is None
    if probe is not None and not os.environ.get("EGMC_PROBE_BIN") and probe_is_stale(repo, probe):
        need_build = True
        print("egmc-probe 早于 SDK 源码，正在重新构建...", file=sys.stderr)
    if need_build:
        if probe is None:
            print("未找到 egmc-probe，正在构建（cargo build -p egmc-core --bin egmc-probe --offline）...", file=sys.stderr)
        rc = run_subprocess(
            repo,
            ["cargo", "build", "-p", "egmc-core", "--bin", "egmc-probe", "--offline"],
        )
        if rc != 0:
            return fail("构建 egmc-probe 失败", 1)
        built = repo / "target/debug/egmc-probe"
        if not built.is_file():
            return fail("构建后仍未找到 egmc-probe 二进制", 1)
        probe = built
    cmd = [str(probe), args.url]
    if args.token is not None:
        cmd += ["--token", args.token]
    for h in args.header or []:
        cmd += ["--header", h]
    if args.call_tool:
        cmd += ["--call-tool", args.call_tool]
        if args.args is not None:
            cmd += ["--args", args.args]
    if args.timeout_ms is not None:
        cmd += ["--timeout-ms", str(args.timeout_ms)]
    if args.max_response_bytes is not None:
        cmd += ["--max-response-bytes", str(args.max_response_bytes)]
    proc = subprocess.run(cmd, cwd=str(repo), capture_output=True, text=True)
    if proc.stdout:
        sys.stdout.write(proc.stdout)
    if proc.stderr:
        sys.stderr.write(proc.stderr)
    rc = proc.returncode
    if rc == 0:
        return 0
    if rc == 2:
        return 2
    return 1


def validate_header_name(name):
    if not isinstance(name, str) or not name:
        raise ValueError("自定义请求头名称必须是非空字符串")
    if any(ch not in HEADER_TOKEN_CHARS for ch in name):
        raise ValueError(f"自定义请求头名称非法: {name!r}（只允许 HTTP token 字符）")
    if name.lower() in RESERVED_HEADERS:
        raise ValueError(f"自定义请求头不允许覆盖协议保留头: {name}（请用 bearerToken 或内置请求头）")


def validate_header_value(name, value):
    if not isinstance(value, str):
        raise ValueError(f"请求头 {name} 的值必须是字符串")
    for ch in value:
        code = ord(ch)
        if not ((0x20 <= code <= 0x7E) or code == 0x09):
            raise ValueError(f"自定义请求头 {name} 的值非法（只允许可见 ASCII / tab，禁止 CR/LF/控制字符/非 ASCII）")
    return value


def validate_url(raw):
    if not isinstance(raw, str) or not raw.strip():
        raise ValueError("url 不能为空")
    if any(ch.isspace() or ord(ch) < 0x20 or 0x7F <= ord(ch) <= 0x9F for ch in raw) or "\\" in raw:
        raise ValueError("url 不能包含空白、控制字符或反斜杠")
    from urllib.parse import urlsplit

    parts = urlsplit(raw)
    if parts.scheme not in ("http", "https"):
        raise ValueError(f"url 仅支持 http:// 与 https://，实际 scheme={parts.scheme!r}")
    if not parts.hostname:
        raise ValueError("url 缺少主机名")
    host_norm = parts.hostname.strip("[]").lower()
    if host_norm in ("0.0.0.0", "::"):
        raise ValueError("url 主机不允许监听通配符（0.0.0.0 / ::）；请使用具体可达地址（如 127.0.0.1 或 localhost）")
    if parts.username or parts.password is not None:
        raise ValueError("url 不允许内嵌用户名/密码；请使用 bearerToken 或自定义请求头")
    if "#" in raw or parts.fragment:
        raise ValueError("url 不允许包含 #fragment")
    try:
        _ = parts.port
    except ValueError as e:
        raise ValueError(f"url 端口非法: {e}")
    return raw


def validate_token(token):
    if not isinstance(token, str) or not token:
        raise ValueError("bearerToken 不能为空字符串（不认证时请使用 null）")
    if any(not (0x21 <= ord(ch) <= 0x7E) for ch in token):
        raise ValueError("bearerToken 只能包含可见 ASCII 字符（禁止空白、控制字符与非 ASCII）")
    return token


def validate_config_obj(obj):
    if not isinstance(obj, dict):
        raise ValueError("配置 JSON 顶层必须是对象")
    for key in obj:
        if key not in ALLOWED_CONFIG_KEYS:
            raise ValueError(f"配置 JSON 含未知字段: {key}（允许 url/bearerToken/headers/timeoutMs/maxResponseBytes）")
    for camel, snake in (
        ("bearerToken", "bearer_token"),
        ("timeoutMs", "timeout_ms"),
        ("maxResponseBytes", "max_response_bytes"),
    ):
        if camel in obj and snake in obj:
            raise ValueError(f"配置 JSON 同时出现 {camel} 与 {snake}，请只保留一个")
    if "url" not in obj:
        raise ValueError("配置 JSON 缺少 url")
    url = validate_url(obj["url"])
    token_raw = obj.get("bearerToken", obj.get("bearer_token"))
    token = None if token_raw is None else validate_token(token_raw)
    headers_out = {}
    headers_raw = obj.get("headers")
    if headers_raw is not None:
        if not isinstance(headers_raw, dict):
            raise ValueError("headers 必须是对象（字符串 → 字符串）")
        seen = set()
        for k, v in headers_raw.items():
            validate_header_name(k)
            validate_header_value(k, v)
            lower = k.lower()
            if lower in seen:
                raise ValueError(f"自定义请求头重复: {k}")
            seen.add(lower)
            headers_out[k] = v
    timeout_raw = obj.get("timeoutMs", obj.get("timeout_ms"))
    timeout_ms = DEFAULT_TIMEOUT_MS if timeout_raw is None else timeout_raw
    if isinstance(timeout_ms, bool) or not isinstance(timeout_ms, int):
        raise ValueError("timeoutMs 必须是整数")
    if not (1 <= timeout_ms <= MAX_TIMEOUT_MS):
        raise ValueError(f"timeoutMs 必须在 1..={MAX_TIMEOUT_MS} 之间，实际 {timeout_ms}")
    max_raw = obj.get("maxResponseBytes", obj.get("max_response_bytes"))
    max_bytes = DEFAULT_MAX_RESPONSE_BYTES if max_raw is None else max_raw
    if isinstance(max_bytes, bool) or not isinstance(max_bytes, int):
        raise ValueError("maxResponseBytes 必须是整数")
    if not (1 <= max_bytes <= MAX_RESPONSE_BYTES_LIMIT):
        raise ValueError(f"maxResponseBytes 必须在 1..={MAX_RESPONSE_BYTES_LIMIT} 之间，实际 {max_bytes}")
    return {
        "url": url,
        "bearerToken": "***" if token is not None else None,
        "headers": {k: "***" for k in headers_out},
        "timeoutMs": timeout_ms,
        "maxResponseBytes": max_bytes,
    }


def cmd_validate_config(args):
    try:
        if args.path == "-":
            text = sys.stdin.read()
        else:
            text = Path(args.path).expanduser().read_text(encoding="utf-8")
        obj = json.loads(text)
        out = validate_config_obj(obj)
    except (OSError, json.JSONDecodeError, ValueError) as e:
        print(f"配置校验失败: {e}", file=sys.stderr)
        return 1
    if args.json:
        print(json.dumps({"ok": True, "config": out}, ensure_ascii=False, indent=2))
    else:
        header_count = len(out["headers"])
        token_state = "set" if out["bearerToken"] else "none"
        print(
            f"OK: url={out['url']} bearerToken={token_state} headers={header_count} "
            f"timeoutMs={out['timeoutMs']} maxResponseBytes={out['maxResponseBytes']}"
        )
    return 0


def build_parser():
    p = argparse.ArgumentParser(prog="egmc", description="EGMC SDK skill companion CLI")
    sub = p.add_subparsers(dest="command", required=True)

    def add_repo(sp):
        sp.add_argument("--repo", help="EGMC 仓库根（默认当前目录向上查找或 EGMC_ROOT）")

    sp = sub.add_parser("version", help="输出 CLI 版本")
    sp.set_defaults(func=cmd_version)

    sp = sub.add_parser("info", help="输出 SDK / skill / 产物 / 文档事实")
    add_repo(sp)
    sp.add_argument("--json", action="store_true")
    sp.set_defaults(func=cmd_info)

    sp = sub.add_parser("preflight", help="核对仓库结构、版本口径、环境与 dist")
    add_repo(sp)
    sp.add_argument("--json", action="store_true")
    sp.set_defaults(func=cmd_preflight)

    sp = sub.add_parser("verify", help="执行 scripts/verify.sh")
    add_repo(sp)
    sp.add_argument("--skip-android", action="store_true")
    sp.set_defaults(func=cmd_verify)

    sp = sub.add_parser("package", help="执行 scripts/package-release.sh")
    add_repo(sp)
    sp.set_defaults(func=cmd_package)

    sp = sub.add_parser("build-rust", help="执行 android/build-rust.sh")
    add_repo(sp)
    sp.add_argument("--abi", help="传给 ABIS 环境变量，如 'arm64-v8a x86_64'")
    sp.set_defaults(func=cmd_build_rust)

    sp = sub.add_parser("build-android", help="执行 android/gradlew 测试/AAR/maven 发布任务")
    add_repo(sp)
    sp.set_defaults(func=cmd_build_android)

    sp = sub.add_parser("probe", help="独立连接探针：initialize → tools/list → 可选 tools/call")
    add_repo(sp)
    sp.add_argument("url", help="Streamable HTTP MCP 端点 URL（http/https）")
    sp.add_argument("--token", help="Bearer token（不会被打印）")
    sp.add_argument("--header", action="append", help="自定义请求头 'Name: Value'，可重复")
    sp.add_argument("--call-tool", help="调用指定工具名")
    sp.add_argument("--args", help="工具参数 JSON 对象（需与 --call-tool 搭配）")
    sp.add_argument("--timeout-ms", type=int)
    sp.add_argument("--max-response-bytes", type=int)
    sp.set_defaults(func=cmd_probe)

    sp = sub.add_parser("validate-config", help="校验 EGMC 客户端配置 JSON")
    sp.add_argument("path", help="JSON 文件路径，或 - 从 stdin 读")
    sp.add_argument("--json", action="store_true")
    sp.set_defaults(func=cmd_validate_config)
    return p


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return args.func(args)
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    sys.exit(main())