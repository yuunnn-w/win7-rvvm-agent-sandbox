# 二次开发

## 原则

优先复用 Linux、OpenSSH 和 RVVM 原生能力。不要为已有标准协议重新发明 shell、文件管理器、任务系统或认证流程。

日常 SSH/SFTP 不经过 `guest/agent-control`。任何新增功能若需要解释来宾业务命令或文件路径，应先证明 Linux 原生能力不能满足。

## 本地检查

```sh
cargo fmt
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-default-features -- --test-threads=1
python3 -m py_compile guest/agent-control
python3 tests/test_guest.py -v
python3 image/check-packages.py
find scripts image -name '*.sh' -type f -exec sh -n {} +
git diff --check
```

也可以直接 `sh scripts/check-core.sh`，它会按上面的顺序执行并自动选择可用的 Python 3 解释器。`tests/test_guest.py` 启动真实的 `guest/agent-control`，需要 Linux procfs；在 Windows 或 macOS 上它跳过并给出原因，不代表网络实现通过。
`image/check-packages.py` 下载 Alpine 官方 riscv64 仓库索引来解析 `image/agent-dev-packages.txt`，因此需要网络；离线开发可以跳过它，CI 的 core 作业会执行。Alpine 把 clang、LLVM、PHP、Java 按版本命名（`clang22`、`php83`、`openjdk21-jdk`），写错的后果是在 riscv64 构建来宾里 `apk add` 才失败，所以改清单必须同步跑这个检查。

`publisher` 集成测试启动真实本地代理、TCP/UDP echo 服务并验证冲突作用域。测试使用端口白名单、PID 白名单和测试端口映射模拟不同来宾网络命名空间；生产环境不设置这些测试变量。

## RVVM 修改

当前直接使用固定上游用户态网络，无本地 TAP 策略补丁。修改 RVVM 提交时更新所有固定位置和 SHA，重新构建最终可执行文件，不能仅依赖 core 测试。

静态库依赖问题已用完整对象清单构建规避，并检查 `elf_load`。若改变构建参数，仍需实际链接 `agent-vm`，检查 `bin_objcopy` 等符号。

## 平台实现

`unsafe` 只在 `engine` 和 `platform`。新增 Win32 API 必须核对真实 Win7 可用性，Wine 结果不能替代真实 Win7。文件路径参数使用 `OsString`，协议文本使用 UTF-8。

发布只在 `release.yml` 手动触发。提交 main 不等于已发布或已通过真实 Win7。
