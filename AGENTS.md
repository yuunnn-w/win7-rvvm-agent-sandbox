# AGENTS.md

接手本仓库的操作约定。设计理由见 `docs/ARCHITECTURE.md`，历史决策见 `docs/adr/`，本文件不重复它们。

## 动手前先读

1. `docs/ARCHITECTURE.md` — 6 条不变量与模块依赖方向（唯一权威）
2. `docs/DEVELOPMENT.md` — 本地开发循环、任务/归档协议、审查清单
3. `docs/SECURITY.md` — 信任边界（哪些东西不是安全边界）
4. 改哪个模块，就读那个模块加上它 `pub` 出来的接口

## 代码在哪

```text
src/main.rs 4 行，只调 cli::main；src/lib.rs 声明模块与 VERSION/RVVM_COMMIT
  cli.rs 730        解析、帮助、退出码；dispatch 是命令注册点
  config.rs 256     Profile(minimal|agent-dev)、NetworkMode(off|isolated|nat)、ConsoleMode(stdio|file)、SshEndpoint 校验
  disk.rs 709       稀疏克隆、备份清单、恢复/重置、pre-restore/pre-reset
  engine/rvvm.rs 386  唯一持有 RVVM 生命周期；`unsafe extern "C"` 只有 line 25（RVVM 与 shim 接口）
                     和 line 341（信号处理）两处
  task/mod.rs 387     TaskSpec/ConnectionConfig 校验（validate() 在 line 76）
  task/ssh.rs 897     libssh2 会话、通道、agent-task 调用点
  transfer/archive.rs 786 USTAR/PAX 解析与落地（TransferLimits::default 在 line 18）
  platform/{windows,unix,lock}.rs 宿主 API、NTFS 稀疏、排他锁
  hash.rs 230 / error.rs 69   无依赖 SHA-256；ErrorCode 与 exit_code()
csrc/rvvm_shim.c 154   只导出 agent_* 符号（board/disk/net/serial/file/io-error/pinned-commit）
guest/agent-task 368   来宾侧 supervisor，Python 标准库
image/ scripts/ patches/ docs/   模板构建、可复现构建脚本、RVVM 补丁、文档
```

规则：`engine`/`task`/`transfer` 依赖领域与平台接口，**领域模块不得反向调用 FFI**；`cli.rs` 内不出现 `unsafe`、不做文件/进程细节。

## 改完必须跑

```sh
sh scripts/check-core.sh      # = git diff --check + cargo fmt --check + clippy -D warnings
                              #   + cargo test --no-default-features + py_compile + sh -n
cargo test --all-features     # 需要下面的环境变量；只跑 core 不能证明 FFI 或 PE 正确
```

feature 门是真实的构建依赖（`build.rs`）：`rvvm` 需要 `RVVM_DIR`、`RVVM_LIB_DIR`、`AGENT_VM_FIRMWARE`，缺任一项直接 panic；`ssh` 需要 `LIBSSH2_LIB_DIR`，`LIBSSH2_DEPS` 给出静态依赖名。完整顺序见 `scripts/build-rvvm.sh` → `scripts/build-libssh2-win.sh` → `scripts/build-win7.sh`。

## 钉版与升级

- Rust：`rust-toolchain.toml` = `nightly-2026-11-28`（`rustc 1.102.0-nightly c82ce1563`），组件 `rust-src,rustfmt,clippy`。
- Win7 产物用**内置 Tier-3 target**：`--target x86_64-win7-windows-gnu -Z build-std=std,panic_abort`，不需要额外 spec JSON。
- RVVM 提交出现在三处，必须同时改：`src/lib.rs:16`、`csrc/rvvm_shim.c:153`、`scripts/build-rvvm.sh:6`（含 `ARCHIVE_SHA`），并同步 `docs/BUILD.md`、`docs/SUPPLY_CHAIN.md`、`.github/workflows/ci.yml` 的固定 URL/哈希。运行时 `agent_rvvm_pinned_commit()` 与 `--version` 会暴露不一致。
- libssh2 `dd154670…`、mbedTLS `3.6.8`（SHA 在 `scripts/build-libssh2-win.sh:6-9`）；固件 `fw_payload.bin` SHA-256 `8699fda8…6471d02`（`scripts/build-win7.sh:6` 的默认值）。
- 任何新 crate 或 C 依赖：先写 ADR，再补 Win7 API 审计、许可证与静态构建证据。

## 不能破坏的行为

- 默认只监听 `127.0.0.1:2222`；`isolated` 策略必须在 TAP 绑定 NIC、启动线程**之前**设置，失败即拒绝启动，不降级为 `nat`。
- 运行时只有一个可写盘：目标已存在就失败，不覆盖；备份/恢复/重置只在停机后，且保留 `pre-restore`/`pre-reset`。
- 所有上限在宿主和来宾**两端**校验：任务 `timeout 1..86400`、`output 4 KiB..64 MiB`、`stdin ≤64 MiB`、`memory 16..16384 MiB`、`pid 1..4096`（`src/task/mod.rs:76` 与 `guest/agent-task:73` 的 `validate_spec` 必须保持同一组范围）；归档默认 `100_000` 条目 / 单文件 `4 GiB` / 总量 `16 GiB`（`src/transfer/archive.rs:18`，来宾侧 `MAX_ARCHIVE`/`MAX_STDIN` 同量级）。
- 错误只能落在 `src/error.rs` 的 `ErrorCode` 上，进程退出码 2–10（`exit_code()`）；控制面不新增裸 `panic!`，平台不支持返回 `Unsupported` 而不是假装成功。
- 主机密钥指纹文件缺失即拒绝连接，除非显式 `--trust-on-first-use`；指纹变化报 `Integrity`，不自动覆盖。

## 协议契约（跨语言，改一边必须改另一边）

- 任务 JSON `format=1`，字段见 `docs/DEVELOPMENT.md` 第 6 节。语义变化时**递增 `format`**，未知字段不能静默忽略；旧来宾必须拒绝未知格式。
- 宿主通过 SSH exec 调用 `agent-task start|wait|status|cancel|import|export`（调用点 `src/task/ssh.rs:632` 起）：spec 走 stdin，任务 ID 走 stdout；归档是 PAX tar，逐块流式，不落整档到内存；`boot_id` 用于判定重启后失联。
- 不通过调用宿主 `tar`/`ssh` 二进制绕过现有校验；不执行不可信宿主归档。

## 加 CLI 命令

`run create inspect backup restore reset verify health poweroff exec task-start task-wait task-status task-cancel import export` 是现有集合。新命令的顺序：先在 `docs/OPERATIONS.md` 写语义/危险性/退出码 → 在 `cli.rs` 的 `dispatch`（line 99）注册并复用 `Cursor` 与解析器 → 实现放领域模块 → 补缺少参数、未知参数、非 Unicode 路径、重复执行、失败回滚的测试。路径值用 `OsString`，选项名和协议字段用 UTF-8；危险动作必须显式确认（如 `--yes`），不能用默认值绕过。

## 提交与发布

- 提交按主题拆分、短祈使句（见 `git log`），`git diff --check` 必须干净。
- CI：`ci.yml` 在 push `main` 或 PR 时跑；`release.yml` 只在 `workflow_dispatch` 或 push 到 `main` 且改动 `Cargo.toml` 时跑，同 tag 的 release 不会被覆盖。
- **不要写 job 级 `if: hashFiles(...)`**（`hashFiles` 只允许 step 级 `if` 与 cache key）。工作流文件一旦非法，GitHub 会无视 `branches`/`paths` 生成 0 秒、无 job 的假失败。
- `import.yml`（`bootstrap-import`）已限定 **`branches: [main]` + `paths: [bootstrap-manifest]`**（`.github/workflows/import.yml:8-9`）。原因：GitHub 对 **tag 推送不评估 `paths` 过滤**（官方 workflow-syntax 文档），只写 `paths` 时任何 tag 推送都会跑这个作业——实测推 `v0.1.0` 就触发过一次，6 秒后失败在 `. ./bootstrap-manifest`（`.github/workflows/import.yml:24`，文件不存在，exit 1；它的全部历史只有那一次运行）。它执行的是 `git push --force origin "$EXPECTED_COMMIT":refs/heads/main`（line 31），会覆盖 `main`，所以 `branches` 过滤器是必须的，不要删。
- 真实 Win7 SP1 未通过时，release 只能是 pre-release／工程验收版；不修改已发布产物，出新产物要升版本。

## 已知问题（别重复排查）

- CI 产物与本地已验证产物**不可字节复现**：`44090da5…`/6,036,992 B 对比 `c3717f29…`/6,030,336 B（仅 `SizeOfInitializedData` 与 PE 时间戳不同，两边都过门禁）。主张 reproducible build 前需先查清构建机差异。
- `image/provision-agent-dev.sh:10` 需要 `image/alpine-3.24.4-packages.lock`，仓库里没有，所以模板镜像构建无法仅凭仓库跑通。
- 真实 Win7、真实 NTFS 稀疏/TRIM、50 次启动、24 小时编译、故障注入均未执行；**Wine 不是 Win7**。
- 开发机若 `core.autocrlf=true`，`git status` 里成片的 `M` 多数只是行尾；判断真实改动用 `git diff --stat`。仓库暂无 `.gitattributes`。

## Code Review Rules

- `unsafe` 出现在 `src/platform/` 或 `src/engine/` 之外，或缺 `SAFETY` 注释 → 要求移入适配层或补注释。
- 新增外部依赖（crate 或 C 库）没有对应 ADR → 先要 ADR、Win7 API 审计与许可证说明。
- 任何接触外部输入的新路径没有大小/数量/时间上限，或失败时静默降级 → 要求补上限并加拒绝路径测试。
- 用 Wine 或 Linux 结果声称真实 Win7 支持 → 要求改为 `support`/`unsupported`/`untested` 三态。
- 只运行 core 测试就认为构建可用 → 要求 `--all-features` 与 `.github/workflows/ci.yml` 的 `win7-pe`（最终 bin，而非测试目标）。
- 覆盖了既有工作盘、删锁“修复”占用、或改动了已发布 release 的产物 → 直接指出，这三条是禁止的。
