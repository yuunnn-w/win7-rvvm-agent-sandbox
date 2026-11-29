# 验证报告

日期：2026-11-29。以下只记录本次改造实际执行的结果。

## 0.3.0（2026-11-29）：第一次跑通镜像流水线与真实启动

以下都是本次实际执行的结果，环境是 Windows 开发机 + WSL2 Ubuntu 24.04（12 核），不是真实 Win7 SP1。

构建与工具链：

- `scripts/build-kernel.sh` 从 kernel.org 取 6.18.62 源码，`defconfig` 加显式开关，产出 `arch/riscv/boot/Image`（该脚本此前从未被真实执行过）。
- `scripts/build-rvvm.sh linux` / `windows`、`build-linux.sh`、`build-win7.sh` 在固定提交上全部成功。PE 5,541,376 字节，子系统版本 6.0，导入表只有 `advapi32/kernel32/msvcrt/ntdll/userenv/ws2_32`，未命中 `ucrt/vcruntime/libgcc_s/libstdc++` 或已知 Win8+ API；在本机 Windows 上 `agent-vm.exe --version` 输出 `agent-vm 0.3.0`。

镜像构建（首次端到端）：

- `alpine-minirootfs-3.24.4-riscv64.tar.gz` 实测 sha256 与 `docs/SUPPLY_CHAIN.md` 的钉版一致。
- provisioning 在 qemu-user chroot 中执行，958 秒完成；`apk add` 把预置清单解析为 **1273 个包 / 4578 MiB**，落盘 rootfs 4.7 GiB、86,136 个文件，另有 1.7 GiB 离线修复缓存。
- 真实安装暴露并修复了四处清单/来宾缺陷：`lapack` 与 openblas 的 `liblapack` 互斥；Alpine 3.24 无 `clang`/`clippy` 包名（应为 `clang22`/`rust-clippy`）；`resize2fs` 属于 `e2fsprogs-extra`；Alpine 的 `gptfdisk` 根本不提供 `sgdisk`，`agent-growdisk` 改用 `sfdisk` + `blockdev`/`last-lba` 校验。
- `image/build-template.sh` 按磁盘大小推导文件系统尺寸，比 sfdisk 实际创建的分区大 1 MiB，来宾内核直接 `EXT4-fs: bad geometry` panic；改为读回真实分区表。

真实启动（Windows PE）：

- 来宾干净启动到用户态：串口日志中服务错误数为 0；`/etc/network/interfaces` 生效后 `udhcpc` 取得 192.168.0.100；`agent-control: ready`、`sshd [ ok ]`、串口 root shell 可用。
- 磁盘增长端到端成立：宿主 `create --disk-size-gib 24` 把 raw 从 16 扩到 24 GiB，来宾内 `resize2fs 1.47.4` 执行，`health` 报告 `disk_free_bytes≈17.5 GiB`。
- 通过的控制面调用：`--version`/`--help`；无参数首启生成 `agent-vm.ini`（2 vCPU/2048 MiB/16 GiB）；缺 image/disk 拒绝启动（rc=3）；`create`；拒绝小于实际占用的容量（rc=3）；`inspect` 报告 used；`backup` → `verify` 正确哈希通过、错误哈希拒绝（rc=8）→ `restore`；`reset` 需要 `--yes`；`start` 后单实例锁拒绝第二个 VM；`health` 返回来宾 JSON；`ports` 显示 `tcp 0.0.0.0:22 0.0.0.0:22 published`，即来宾 sshd 被透明发布到宿主。

未通过 / 待排查：

- **优雅关机仍未通过**（已修一处，根因未定位）：
  - 已确认并修复：`agent-control` 执行的是 `sh -c "sync; poweroff"`，busybox 的 `poweroff` 在 `/sbin`（不在该服务的 PATH 中），`check=False` 又把失败吞掉，所以来宾毫无动静。现在改为 `/sbin/poweroff` 并在失败时写串口。
  - 修复后复测仍不通过：`stop` 等待 276 秒（新预算 300 秒）后超时，VM 进程存活，`health` 仍返回 JSON，串口里既没有关机日志也没有新加的失败诊断——即来宾没有执行到失败分支。剩余怀疑点是控制通道的连接模型（`tunnel()` 会独占该连接的处理循环）与 RVVM 对 Linux 触发 poweroff 的观察；`reboot` 同理未验收。
  - 对照证据：从 U-Boot 命令行执行 `poweroff` 时，`agent-vm` 能正常观察到退出（`agent-vm: stopped; ...`）。所以宿主侧的退出监听本身是通的，问题在来宾内部的下发路径。
- **端口冲突路径已验证有效**：宿主 22 被占用时，串口出现 `agent-control: host tcp 0.0.0.0:22 port conflict; stopped guest pid(s) 700`，只停掉来宾 sshd，VM 与控制通道继续工作 ✓（AGENTS.md 原则 6）。
- 观察到的隧道不稳定：长时间运行后对已发布 22 端口的连接会立刻被关闭（有时能完成与来宾 OpenSSH 10.3 的密钥交换，有时连接建立即断开）。需要独立复现，可能与上面的连接模型相关。
- `--console stdio` 的 stdin 先被 U-Boot 消耗：管道输入会打断 autoboot 并被当作 U-Boot 命令解析，已在 `docs/OPERATIONS.md` 说明。
- 在 Git Bash + 含中文的工作目录里，不带 `--instance` 的 `ports`/`health` 拼出了畸形路径（`\?\D:/\/Code/...`）并失败；带 `--instance` 正常。需要在原生 cmd.exe 下复现确认是否为产品缺陷。
- 自动化脚本把 `start` 的输出做命令替换捕获时会一直不返回（后台 VM 进程持有继承来的管道句柄）；脚本改为不捕获后正常。

仍未验证：真实 Win7 SP1 交互（双击、控制台、强杀恢复）、真实 NTFS 上的 TRIM/fstrim 效果、长时运行、UDP 客户端识别歧义、多实例压力。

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

- 新模板的优雅关机（stop/poweroff）与重启；启动、网络、发布、扩容链路已在 0.3.0 一节记录为通过。
- Wine 与真实 Win7 SP1 的双击控制台、reboot、poweroff、后台存活和任务管理器强杀恢复。
- 真实 NTFS 稀疏与 TRIM。
- UDP 客户端误识别、复杂服务重启、长期运行和多实例压力测试。

旧版 0.1.0 的 Linux/Wine 验收证据不能自动证明 0.2.0 新控制面和新网络架构。需要新模板和目标环境继续执行这些门禁。
