# 验证报告

日期：2026-11-29。以下只记录本次改造实际执行的结果。

## 已通过

- 钉版 `nightly-2026-11-28` 下 core／all-features Clippy `-D warnings` 和 25 项单元／集成测试。
- exe 同目录配置首次生成（2 vCPU／2048 MiB／8 GiB）、空启动路径拒绝、image/disk 决策和命令行覆盖。
- 新建工作盘按配置扩容、已有盘显式扩容、拒绝缩小，以及同进程锁路径回归。
- 容量检查按真实 MBR/GPT 分区偏移和真实 mkfs.ext4 超级块核对；已用空间 120% 与失败清理有回归。
- 全局单实例锁拒绝重复 VM，释放后可重新获取；UDP 客户端映射主动关闭和空闲回收。
- 固定 LLVM-MinGW 下完整 Win7 PE 构建通过，约 5.3 MiB；只导入 Win7 系统 DLL，未命中禁止的 Win8+ API。
- RVVM 源码审查确认 reboot 在同一机器 reset，poweroff 才停止事件循环；控制台和宿主强杀尚未做真实 Win7 端到端验收。
- 原生 TCP/UDP 数据面：宿主发布器、私有控制通道、来宾代理、实际 echo 客户端往返。
- 来宾 loopback 服务发现和隧道。
- 宿主端口冲突：停止对应来宾测试服务，控制代理继续运行，冲突记录可供查询。
- JSON 控制帧、Unicode 和二进制分块测试。
- 磁盘锁、稀疏克隆、备份、恢复和重置核心测试。
- Python 代理语法、Shell 脚本语法和 `git diff --check`。
- Windows 开发机上 `sh scripts/check-core.sh` 完整通过：`git diff --check`、`cargo fmt --check`、core Clippy `-D warnings` 和 23 项 Rust 测试。该机的 `python3` 是 Store 占位程序（退出码 49），脚本改为探测可用解释器后使用 `python`；来宾集成测试因缺少 procfs 明确跳过，仍由 CI 的 Linux `core` 作业实际执行。
- 固定 RVVM 源码构建，完整 Linux `--all-features` 编译、测试和最终 `agent-vm` 可执行文件链接。
- 最终 CLI `--version` 和 `--help` 实际运行。

修复：上游 RVVM 静态-only 对象清单遗漏 `elf_load`，导致最终 bin 出现 `bin_objcopy` 未定义；构建现在生成完整对象集合并检查归档。

## 尚未验证

- 使用新模板完整启动 Alpine、原生 sshd/SFTP 和真实 RVVM 自动发布链路。
- Wine 与真实 Win7 SP1 的双击控制台、reboot、poweroff、后台存活和任务管理器强杀恢复。
- 真实 NTFS 稀疏与 TRIM。
- UDP 客户端误识别、复杂服务重启、长期运行和多实例压力测试。

旧版 0.1.0 的 Linux/Wine 验收证据不能自动证明 0.2.0 新控制面和新网络架构。需要新模板和目标环境继续执行这些门禁。
