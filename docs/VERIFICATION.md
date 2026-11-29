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

- **优雅关机已打通**（`ba2e092` + `1960c0c` + `329b458`）：`agent-vm stop` 在 138 秒内返回 `stopped=true`，串口依次出现 `The system is going down NOW!` → `Requesting system poweroff` → `reboot: Power down`，VM 进程退出、实例记录清理干净。之前的"完全不动"由两件事叠加：来宾代理调用了 PATH 之外的 `poweroff` 且失败被吞；以及宿主端口冲突把来宾 sshd/服务停掉导致后续判断全部失真。实测关机需要 ~3 分钟（12 核宿主），等待预算提高到 600 秒并在文档里写清。
- **已发布端口的连接立刻断开**的根因是 Windows 特有的 socket 语义：监听套接字设为非阻塞后 `accept()` 返回的连接也继承非阻塞，`io::copy` 立刻以 WouldBlock 结束（Linux 不继承，所以同一代码在 WSL 正常）。修复是把这些连接改回阻塞模式（`329b458`）。修复后：带内置公钥的 root SSH 登录成功、来宾内 `gcc` 编译运行 `c-ok`、`go run` 输出 `go-ok`、来宾 `python3 -m http.server 8831` 被自动发布且宿主 `curl` 得到 200、`ports` 同时列出 22 与 8831。
- **端口冲突不再破坏来宾**：`1960c0c` 起，宿主端口占用只记录为 `host-port-conflict-retrying` 并每两秒重试绑定，不再停止来宾服务（旧行为会让 22 永久不可发布，也就失去了进入虚拟机的唯一入口）。Linux 集成测试改为断言"冲突期间来宾服务存活、宿主端口空出后自动发布"。
- 一次 `start` 遇到过 U-Boot 停在 `Hit any key to stop autoboot` 而不继续引导（串口日志只有 78 行，来宾未启动，`stop` 因此报无控制通道）。未能稳定复现，怀疑与后台进程的 stdin 指向 NUL 时固件控制台读到幻影按键有关；处理方向是给非交互启动禁用串口输入或延长引导延迟。同时 `329b458`/`ecbffc0` 保证未通过验证的 `start` 不再留下无人管理的僵尸 VM。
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

- `reboot` 的原生复位路径未验证；优雅关机已通过但需要几分钟。
- 真实 Win7 SP1 上的关机耗时、U-Boot  autoboot 偶发被中断的问题，以及多并发隧道下的稳定性。
- Wine 与真实 Win7 SP1 的双击控制台、reboot、poweroff、后台存活和任务管理器强杀恢复。
- 真实 NTFS 稀疏与 TRIM。
- UDP 客户端误识别、复杂服务重启、长期运行和多实例压力测试。

旧版 0.1.0 的 Linux/Wine 验收证据不能自动证明 0.2.0 新控制面和新网络架构。需要新模板和目标环境继续执行这些门禁。
