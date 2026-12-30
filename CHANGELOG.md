# EGMC 更新记录

## 0.1.2 — 2026-12-30

Review loop 反复扫描 → 修复 → 复审收敛（SDK 0.1.2 / skill V1.0.2 / EGMC CLI 1.0.2）。

### SDK 修复

- SSE：命中期望 JSON-RPC `id` 后立即返回，不再解析同连接残留的半行/后续事件（避免成功响应被误判 `parse` 或 `response_too_large`）；SSE 事件为 JSON-RPC 批量数组时明确 `parse` 错误（新增回归测试）。
- stdio：超时取消时保留已读半行到 `pending` 缓冲，下一次请求继续读取，流不错位（新增超时→ping 回归测试）；`stderr` 改固定 4 KiB 缓冲后台排水，避免超长 stderr 行无界分配。
- HTTP 协议：显式 `"error": null` 与 `result` 并存时按成功处理；`connect()` 在 initialize / initialized 阶段失败时尽力 `DELETE` 清理已创建会话；`egmc-probe` 在业务调用失败路径也会 `close()` 释放会话；`EgmcError::config` 统一携带 `phase=config`。
- 配置：URL 拒绝空白/控制字符/反斜杠与通配符主机 `0.0.0.0` / `::`；传输层 URL 规范化（IDN → punycode）；camelCase / snake_case 同字段别名不得同时出现；`EgmcStdioConfig` / `HostStdioConfig` 的 `Debug` 对 args / env 值脱敏（仅显示 `args_count` 与 env 键名）；声明 Rust MSRV 1.85。
- JNI / Android：`EgmcClient` 同一把锁串行公共方法（含 `close`），消除并发 close 与调用竞态；只读 getter 不参与调用锁，JNI 网络调用不再持实例锁，UI 查询不会被在途请求阻塞（JVM 冒烟新增慢请求期间 getter 非阻塞断言）；`complete()` 错误 phase 修正为 `completion/complete`，并校验空白 argument name 抛 `invalid_argument`；Rust `EgmcClient::close(&self)` 支持共享引用幂等关闭。
- 测试：Rust 30 例（host 6、core/client 19、stdio 5）+ 1 doctest；JVM 10 例；JNI 符号集合由 verify 精确比对 17 个契约符号。

### skill `egmc` V1.0.2（EGS 复审）

- 同步 0.1.2 基线、URL 规则、JSON 别名约束、getter 非阻塞与 `close(&self)` 事实；更新 probe 自动重建过期二进制说明；`egs-lint` PASS，双副本字节一致。

### EGMC CLI 1.0.2

- `validate-config` 同步 URL 通配符/空白规则、空 `#fragment` 拒绝与重复别名拒绝；
- `preflight` 增加 Java 版本 < 17 警告；
- `probe` 检测 `egmc-probe` 早于 SDK 源码时自动重建，`EGMC_PROBE_BIN` 指向不存在文件时报错；
- `verify.sh` 增加 17 个 JNI 符号集合精确 diff 与 CLI 自检（version/info/validate-config）。

### 发布集

- dist 五件对应 0.1.2；`scripts/verify.sh` FAIL=0；与 EGM 0.10.1 互操作与 `egmc probe` 复跑通过；远端资产 SHA-256 回读一致。

> 本文件记录 EGMC SDK / skill / CLI 的版本变更。SDK 与 AAR 同版本；skill 版本独立（`V<major>.<minor>.<patch>`）；CLI 跟随 skill 版本。

## 0.1.1 — 2026-12-30

Review 修复与 EGS 复审（SDK 0.1.1 / skill V1.0.1 / EGMC CLI 1.0.1）。

### SDK 修复

- SSE：多行 `data:` 累计超过 `maxResponseBytes` 时不再静默丢弃事件，明确返回 `response_too_large`（新增 SSE 单测）。
- 配置：`bearerToken` 校验统一收紧为可见 ASCII（0x21..=0x7E），非法非 ASCII token 在配置校验 / `Builder.build()` 阶段即报 `config`（补齐 Rust / Kotlin 回归用例）。
- stdio：单行读取改为有界（`read_line_limited`），超长行直接 `response_too_large`，避免无界内存分配（新增单测）。
- JNI：`nativeClose` 持锁执行 close，消除与并发 connect / 业务调用的竞态。
- 回归：Rust 24 例（新增 connection refused、stdio 超长行等）+ 1 doctest，JVM 10 例，JNI 冒烟保持 `[smoke] PASS`；与 EGM 0.8.0 真实 MCP Server 互操作复跑通过。

### skill `egmc` V1.0.1（EGS 复审）

- 同步 0.1.1 基线、token 可见 ASCII 规则、Android 明文 HTTP（usesCleartextTraffic / network security config）坑表与红线；
- 固定事实压缩、错误与门面事实合并；`egs-lint` PASS，双副本字节一致。

### EGMC CLI 1.0.1

- `validate-config` 与 SDK 校验同步：token 仅可见 ASCII；拒绝含空白/控制字符/反斜杠的 URL；
- `preflight` 增加 `egmc-jni` 依赖版本检查。

### 发布集

- dist 五件对应 0.1.1；`scripts/verify.sh` FAIL=0；远端资产 SHA-256 回读一致。

## 0.1.0 — 2026-12-29

首个可发布版本：EGMC — Elegant Geek MCP Client（独立 MCP 客户端 SDK 组件）+ `egmc` skill V1.0.0 + EGMC CLI 1.0.0。

### SDK（Rust + Android AAR）

- `egmc-core` 0.1.0：
  - Streamable HTTP 客户端（主）：`initialize` 协议版本协商、`notifications/initialized`、`Mcp-Session-Id` 保存与回传、`MCP-Protocol-Version` 后续请求携带、`DELETE` 会话终止；
  - JSON 与 SSE 两种响应解析（连续 `data:` 聚合、跳过空预热事件、按 JSON-RPC `id` 关联响应并提前结束流）；
  - 完整方法：`tools/list`（自动翻页）、`tools/call`、`resources/list`、`resources/read`、`resources/templates/list`、`prompts/list`、`prompts/get`、`completion/complete`、`ping`、`call_raw`；
  - 结果模型保留原生 `content` / `structuredContent` / `isError` / 扩展字段与 `raw` JSON；`isError=true` 与协议错误严格区分；
  - 错误模型 `EgmcError`：`code` / `message` / `httpStatus` / `rpcCode` / `phase` / `data`，401/403/404/406/413/415/429/502/503/504 明确映射；超时、响应体超限（默认 4 MiB）、连接/解析/协议错误均有稳定错误类别；
  - 配置 `EgmcClientConfig` + 严格校验（http/https、禁止 URL 内嵌用户名密码、禁止覆盖保留头、token/headers 不回显）；`timeoutMs` 默认 30 s；请求级互斥（串行）+ 可配置超时；
  - stdio 传输（Rust/桌面）：子进程换行分隔 JSON-RPC，不内置重试；
  - `egmc-probe` 独立连接探针二进制（供 CLI `probe` 复用）。
- `egmc-host` 0.1.0：hyper + rustls(ring + webpki roots) Streamable HTTP 传输、增量 SSE 解析器、stdio 传输、响应体大小上限与 HTTP 状态映射。
- `egmc-jni` 0.1.0：17 个 JNI 导出符号，统一 JSON 信封（`{"ok":true,"data":...}` / `{"ok":false,"error":{...}}`），不向 JVM 抛原生异常，句柄表防 double-destroy，所有入口 `catch_unwind`。
- Android AAR `com.elegantgeek.egmc:egmc:0.1.0`：
  - Kotlin 门面 `EgmcClient` + `Builder` + `EgmcException` + 模型类型（`EgmcServerInfo` / `EgmcCapabilities` / `EgmcTool` / `EgmcToolResult` / `EgmcResource` / `EgmcResourceTemplate` / `EgmcResourceContent` / `EgmcPrompt` / `EgmcPromptResult`）；
  - `connect()` / `close()` / 网络请求均为阻塞调用，KDoc 明确禁止 Android 主线程调用；
  - minSdk 24 / compileSdk 35 / JDK 17 / ABI `arm64-v8a`；AAR 清单合并 `INTERNET`；consumer ProGuard 保留公共 API 与 JNI 桥面；
  - 附本地 JVM 单测（Builder 校验、模型解析、真实 JNI 冒烟：initialize → tools/list（SSE + 分页）→ tools/call → resources/prompts/completion → close）。

### skill `egmc` V1.0.0

- 路径：`skills/egmc/SKILL.md`（与用户技能目录双副本一致）；
- 薄 skill + 厚 CLI：只保留职责边界、核心规则、接入流程、坑表、红线；固定事实/命令/校验走 `egmc` CLI；
- 触发词与负向边界：不用于 EGM 服务端 SDK、不用于通用 MCP 协议概念问答、设备连通/端口治理按各自独立工具处理。

### EGMC CLI 1.0.0

- `skills/egmc/egmc.py`（Python 3 标准库零依赖，命令名 `egmc`，安装软链 `~/.local/bin/egmc`）；
- 子命令：`info`、`preflight`、`verify`、`build-rust`、`build-android`、`package`、`probe`、`validate-config`、`version`；
- `probe` 复用 Rust 探针二进制（同一套协议/SSE/会话规则），不打印 token 明文。

### 验证与发布集

- `scripts/verify.sh` 全量验收（Rust build/test/doc/fmt/clippy、Android AAR/maven/POM/摘要/字节码/JNI 符号、JVM 测试、发布集五件与 SHA-256、文档/版本/skill 双副本一致）；
- `scripts/package-release.sh` 生成 `dist/` 五件：`EGMC-0.1.0.aar`、`EGMC-0.1.0-maven.zip`、`EGMC-0.1.0-src.tar.gz`、`EGMC-CHANGELOG-v0.1.0.md`、`EGMC-SHA256SUMS-v0.1.0.txt`；
- 互操作验证：Rust 集成测试覆盖 JSON/SSE/分页/错误/超时/上限，JVM 冒烟覆盖真实 JNI 全链路；与 EGM 0.8.0 真实 MCP Server 完成 initialize → tools/list → tools/call 互操作验证。
- 已知限制：Android AAR 仅 HTTP（stdio 仅 Rust/桌面）；不内置 OAuth、自动重连；无 UI / 无配置持久化。
