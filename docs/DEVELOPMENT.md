# 二次开发指南

## 1. 先读哪些文件

1. `README.md` 了解能力和边界；
2. `docs/ARCHITECTURE.md` 掌握不变量和依赖方向；
3. `docs/adr/` 理解决策原因，避免重复走弯路；
4. `src/error.rs`、`config.rs`、`disk.rs` 了解错误和持久化基础；
5. 根据任务进入 `engine/`、`task/`、`transfer/` 或 `platform/`。

建议开发者保留一张“输入来源—信任边界—资源上限—失败回滚”清单。任何新路径都要能回答这四项。

## 2. 本地开发循环

```sh
cargo fmt
cargo clippy --no-default-features -- -D warnings
cargo test --no-default-features
cargo test --all-features   # 需要静态库环境变量，见 BUILD.md
python3 -m py_compile guest/agent-task
find scripts image -name '*.sh' -exec sh -n {} +
git diff --check
```

修改 RVVM 补丁后必须重建静态库；`build.rs` 会跟踪 `librvvm_static.a` 的时间戳并触发重链。仅运行 core 测试不能证明 FFI 或最终 PE 正确。

## 3. 添加一个 CLI 命令

1. 在 `docs/OPERATIONS.md` 写用户语义、危险性和退出码；
2. 在 `cli.rs` 的 `dispatch` 注册，并复用 `Cursor`、连接与任务解析器；
3. 把实际逻辑放进领域模块，不在 CLI 内实现 FFI 或文件操作细节；
4. 路径值使用 `OsString`，选项名和协议字段使用 UTF-8；
5. 添加缺少参数、未知参数、非 Unicode 路径、重复执行和失败回滚测试；
6. 危险动作必须显式确认，不能用默认值绕过。

## 4. 添加一个平台能力

平台代码放在 `platform/`，使用相同 Rust 接口覆盖 Windows 与 Unix。要求：

- Win32 句柄由 RAII 对象管理；结构体使用 `#[repr(C)]` 并核对 Win7 32／64 位布局；
- 每个 unsafe 块写 SAFETY 注释，检查返回值、长度、溢出和所有权；
- 不使用 Win8+ API 的隐式链接；确需运行时分派时须单独验证真实 Win7 回退；
- 平台不支持时返回 `Unsupported`，不得假装成功；
- 添加 Wine 测试，但真实 Win7 仍是独立结论。

## 5. 修改 RVVM

1. 先确认固定上游是否已有修复；
2. 保持补丁最小并限制在 MPL 文件；
3. 在补丁和 ADR 中说明安全／性能动机；
4. 将补丁应用到固定提交，运行引擎编译、启动、SSH、TRIM 和故障测试；
5. 升级提交时更新 `RVVM_COMMIT`、归档哈希、供应链文档和 CI；
6. 不复制 RVVM GPL 参考 CLI 到本项目。

## 6. 修改任务协议

任务 JSON 当前格式为 1，字段如下：

| 字段 | 类型与约束 |
|---|---|
| `format` | 整数 1 |
| `id` | 1–64 位安全 ASCII，不以点开头 |
| `cwd` | `/workspace` 或其规范子目录 |
| `command` | 非空字符串数组，不含 NUL，不经 shell 拼接 |
| `environment` | 白名单键到字符串的映射 |
| `timeout_seconds` | 1–86400 |
| `output_limit` | 每路 4 KiB–64 MiB |
| `memory_limit_mib` | null 或 16–16384 |
| `pid_limit` | null 或 1–4096 |
| `stdin_base64` | 严格 Base64，解码后不超过 64 MiB |

宿主和来宾必须同时校验。新增字段时旧版来宾应拒绝未知格式；需要改变语义时递增 `format`，不要静默忽略未知字段。来宾 `start` 原子创建任务目录，supervisor 分离进程组并负责超时、取消、输出排空和最终状态。`boot_id` 用于识别重启后失联任务。

## 7. 修改归档协议

导入使用宿主生成的 USTAR/PAX；导出逐块解析，不在内存保存整个归档。需要新文件类型时先解释 Windows 上的等价物和逃逸风险。不要通过调用宿主 `tar` 来绕过现有校验。必须测试：空归档、重复条目、长路径、校验和、PAX 长度、文件变化、磁盘满、目标已存在、链接和特殊文件。

## 8. 调试

- `AGENT_VM_DISK_TRACE=1` 输出稀疏克隆阶段，不记录文件内容；
- `AGENT_VM_SSH_TRACE=1` 需要带 logging 的 libssh2，输出 KEX／认证／错误／socket，不包含完整负载；正式构建关闭 debug logging；
- 串口启动日志由 `--console file` 保存且有硬上限；
- 任务状态、输出和 supervisor 状态位于来宾任务目录，可用 `task-status` 和 `task-wait` 重查。

## 9. 代码审查清单

- 是否改变信任边界或需要新 ADR？
- 是否有上限、超时、取消、回滚和退出码？
- 是否存在整数溢出、路径穿越、双重释放、句柄泄漏或栈上大对象？
- 是否只测了测试目标而漏掉最终 bin？
- 是否更新了文档、锁文件、许可证与验证结果？
- 是否把 Wine 或未执行项目错误写成真实 Win7 通过？
