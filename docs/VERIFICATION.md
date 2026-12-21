# 验证报告

日期：2026-11-29 与 2026-11-30。以下只记录实际执行过的结果，并注明环境。

## 0.3.0 增补（2026-11-30）：完整镜像与交叉编译

环境：Windows 开发机 + WSL2 Ubuntu 24.04（12 核 / 32 GB）。**不是真实 Win7 SP1**；所有"能跑"的结论都指这两处。

### 固定输入与下载来源

- 内核 `linux-6.18.65.tar.xz`，SHA-256 `c92606f956f09dc50b5a0e2af9e86763fce27ada1647de97f8d1ac8cfc95801d`，从 `mirrors.tuna.tsinghua.edu.cn/kernel/v6.x` 下载并按 SHA 校验；`scripts/build-kernel.sh` 生成的 `.config` 里 `CONFIG_POWER_RESET=y`、`CONFIG_POWER_RESET_SYSCON=y`、`CONFIG_POWER_RESET_SYSCON_POWEROFF=y`、`EXT4_FS`、`BLK_DEV_NVME`、`R8169` 全部为 `y`（无 initrd）。12 核构建约 3 分钟。
- `alpine-minirootfs-3.24.4-riscv64.tar.gz` 实测 SHA-256 与钉版一致（`010683db…`），从 TUNA 的 alpine 镜像取。
- 包名清单 244 条，`image/check-packages.py` 对 v3.24 riscv64 main+community 全部解析成功（含新加的 `qemu-x86_64`）。
- Rust：`AGENT_RUST_DIST=https://rsproxy.cn` 可用（riscv64gc-unknown-linux-musl 宿主的包也能取到）；每个包按 channel 文件里的 `xz_hash` 校验。

### 镜像规模（实测）

| 项 | 值 |
|---|---|
| provisioning 解析并安装 | **1325 个包 / 5103.7 MiB**（qemu-user chroot 内约 4 分钟 + 离线缓存 fetch） |
| `/opt/agent-apk-cache`（离线修复缓存） | 1.9 GB |
| `/opt/debian-mingw`（Windows 交叉 chroot） | 1.2 GB |
| `/opt/sysroot-x86_64-linux-gnu`（x86_64 C/C++） | 68 MB |
| `/opt/sysroot-x86_64-linux-musl`（Rust musl 链接驱动） | 48 MB |
| `/opt/rustup`（stable 1.100.1 + nightly-2026-11-28） | 2.0 GB（1,293,247,129 + 741,548,758 字节） |
| 模板文件 | 16 GiB 逻辑 / **11 GB 实占**；`guest_fs_used_bytes=11,084,091,392`，120% 门禁 = 13,300,909,671 < 16 GiB ✓ |
| 交付模板（最终验收所用） | SHA-256 `bdf031f415c068a178d55ef93e597b8051cd36692162662dede5d9f0d09696e7`，由 HEAD `56a4bb6`（含关机路径两处修复）的 `image/` 流程构建；复制到 Windows 后两侧 `sha256sum -c` 一致（16 GiB 逻辑，字节完全相同）。注意这份 Windows 副本落在带目录级 NTFS 压缩的树里，因此它是压缩文件（`allocated_bytes≈6.5 GB`），不是稀疏文件——空间回收的测量在未压缩目录里做 |

预置的 Rust 记录在镜像的 `/etc/agent-rust-toolchains.txt`：stable 带 `riscv64gc-unknown-linux-musl`、`x86_64-pc-windows-gnu`、`x86_64-unknown-linux-musl`、`x86_64-unknown-linux-gnu` 的目标 std；nightly 带 `rust-src`（`-Z build-std`）。

### Win7 PE（交付物）

本轮最终验证用的 `agent-vm.exe` 5,539,328 字节，SHA-256 `a1df764372ffda274c817b8a40a4d6fa94b3d4dcd541bceda838152fd1f9b7ae`
（HEAD `83ea6c6`，包含本节所有修复）。它导入表只有 `ADVAPI32/KERNEL32/USERENV/WS2_32/msvcrt/ntdll`；
禁用 API（`WaitOnAddress`、`WakeByAddress*`、`ProcessPrng`、`GetSystemTimePreciseAsFileTime`、`GetTempPath2W`、
`SetProcessDpiAwarenessContext`、`CreatePseudoConsole`、`SetThreadDescription`）命中 0。CI 的 `win7-pe` 作业与
Wine win7 冒烟门禁同样通过。

同一轮里先后构建过 `789eebf3…`（HEAD `56a4bb6`，用于交叉编译、稳定性与空间回收三个阶段）与
`65663d62…`（HEAD `73c9a27`，用于端到端复跑），差异仅是本文所列的宿主侧修复；镜像没有变化
（模板始终是 `bdf031f4…`）。相邻两次源码相同或仅文档/来宾脚本不同时，构建出的 PE 字节一致
（`c075f625…` 与 `60588a5e…` 各自都被复现过），这是构建可复现的正面证据；跨机器（CI 与本地）
不承诺字节一致，见 `docs/SUPPLY_CHAIN.md` 的"可复现性"。

### Windows 端到端（最终交付物：模板 `bdf031f4…` + PE `789eebf3…`）

验证脚本在宿主机的 `test/` 目录（不在仓库内；本轮部分阶段是在同盘的 `test-run/`、`D:gent-vm-trim-test` 里跑的，产物与 HEAD 一致，原因见 `test/README.md`）。完整输出就是同目录下的 `out-*.log`。

- `create --image agent-template.img --disk work-final/w.img` → 工作盘 16 GiB 逻辑 / `allocated_bytes=6,978,662,400`。⚠️ 这个数**不是**稀疏占用：`D:\Code\Rust` 整棵树带目录级 NTFS 压缩，复制过去的模板与工作盘都是压缩文件（`Get-Item` 属性里有 `Compressed`），所以 6.5 GB 是压缩后的体积（同一张盘 `guest_fs_used_bytes=11,099,574,272`）。空间回收的测量因此换到未压缩目录里做，见"discard/fstrim 的正式测量"。
- `start` → **21 秒**内 `agent-control: ready`；`ports` 显示 `tcp 0.0.0.0:22 0.0.0.0:22 published`；`health` 返回 `image_release=alpine-3.24.4`、`disk_free_bytes=6,061,391,872` 与来宾 `boot_id`。
- 带内置公钥的 root SSH 成功：`SSH_USER=root KERNEL=6.18.65 RELEASE=alpine-3.24.4`。
- 来宾内预置工具链（断网直接可用）：gcc/g++/gfortran **15.2.0**、clang **22.1.3**、rustc/cargo **1.100.1**（预置 rustup，而不是发行版的 1.96）、python **3.14.10**、node **v24.22.3**、openjdk **21.0.13.1**、maven **3.9.16**、podman **5.8.11**、debootstrap **1.0.142**。
- 来宾内编译运行：C `c-ok`、Go `go-ok`。
- 来宾里 `python3 -m http.server 8831`（绑定 127.0.0.1）→ 宿主 `curl` 得到 **200**；`ports` 同时列出 `tcp 127.0.0.1:8831 127.0.0.1:8831 published` 与 22。
- `stop`：**rc=0、7 秒**，串口依次 `The system is going down NOW! → Sent SIGTERM → Sent SIGKILL → Requesting system poweroff → r8169 eth0: Link is Down → reboot: Power down`；按工作集统计**没有残留 VM 进程**。修复前同一件事是 600 秒超时（rc=6）+ 一个占满一核且杀不掉的进程，两处根因见上文。


### 来宾内的交叉编译（最终交付物：模板 `bdf031f4…` + PE `789eebf3…`，8 vCPU / 6 GiB，整阶段 rc=0）

| 测试 | 结果 |
|---|---|
| C → Windows PE（`-D_WIN32_WINNT=0x0601 -static -Wl,--subsystem,console:6.1`） | 产出 112,875 字节 PE，`win7-check`：**ok（只导入 Win7 可用的 API）** |
| C++ → Windows PE | 同上：**ok** |
| 防线：引用 `WaitOnAddress` | **链接期** `undefined reference to 'WaitOnAddress'`（不是运行期才发现）✓ |
| CMake + `/opt/mingw/toolchain-x86_64-w64-mingw32.cmake` | `h.exe: PE32+ executable for MS Windows 6.01 (console), x86-64` + 审计 **ok** |
| C → x86_64 Linux（`x86_64-linux-gnu-gcc`，默认 `-static`） | `ELF 64-bit … statically linked, for GNU/Linux 3.2.0`，来宾内 `qemu-x86_64` 运行 **cross-c-ok**；同一产物拷到 x86_64 主机上直接运行 **✓** |
| C++ + `/opt/x86_64-linux-toolchain-gnu.cmake` | 静态 ELF，来宾内运行 **cross-cxx-ok** |
| Rust → `x86_64-unknown-linux-musl` | 9.80 秒构建完成（用预置的 musl sysroot 当链接驱动），来宾内 `qemu-x86_64` 运行 **cross-rust-ok** |
| Rust → `x86_64-pc-windows-gnu`（预编译 std） | 能构建链接，但审计判 **NOT-Win7**：导入 `WaitOnAddress`、`WakeByAddressSingle`、`WakeByAddressAll`、`GetSystemTimePreciseAsFileTime`、`ProcessPrng` —— 这就是 Win7 必须走 tier-3 `x86_64-win7-windows-gnu` + `-Z build-std` 的实测依据 |
| Go → `GOOS=linux GOARCH=amd64` / `GOOS=windows` | x86_64 Linux 产物运行 **cross-go-ok**；Windows 产物 `PE32+ … for MS Windows 6.01 (console)`（Go ≥1.21 官方只支持 Win10+，仅作能力演示） |
| `agent-cross` / `chroot-tool` | 进入 chroot 与调用交叉链都可用；bind 挂载由 `/etc/fstab` 预置，包装命令会在 chroot 内按路径重新进入工作目录 |
  ⚠️ 已交付的模板里 `agent-cross` 的横幅打印 `(unknown)`：它读的是不存在的 `/etc/debian_release`。功能不受影响（chroot 与包装命令都工作，`x86_64-w64-mingw32-gcc (GCC) 14-win32` 可调用），已在 `de1d527` 改为读 `/etc/os-release`，下一份模板会带上。

### 本轮实测发现并修复的缺陷

1. `build-mingw-chroot.sh` 要求 chroot 目录预先存在，和它自己的用法矛盾。
2. CMake 工具链文件与 `win7-check` 都按绝对路径找 chroot 里的程序；那些是**只在 chroot 内可解析**的符号链接，从来宾侧看是悬空的 → 所有包装命令的判断改为在 chroot 内进行。
3. `chroot(1)` 换根后原工作目录在新根里没有名字，任何相对路径参数都会失败（`cc1: fatal error: h.c`）→ 包装命令先 bind 再按路径 `cd`。
4. 包装命令把程序名当参数又传了一遍（`ld: unknown architecture of input file …-gcc`、`ar: invalid option`）。
5. Rust 预置：Alpine 的 `rustup` 包只装 `rustup-init`；rust 组件包是 rust-installer bundle，必须用它自带的 `install.sh --prefix=`；缺 rustup 的记账文件时 `rustup target list` 报 "missing manifest"；shim 是指向 `/usr/bin/rustup-init` 的、只在来宾内可解析的链接，构建机上 `os.path.exists` 为假导致包装命令一个都没生成（来宾里 `cargo` 仍是 1.96）。
6. `provision-agent-dev.sh` 结尾清空 `/tmp`，预置脚本必须换位置（文档已改）。
7. `platform::existing_ancestor`：`--disk work.img`（不带目录的相对路径）失败并打印空路径 —— 两处重复实现合并为一个并补测试。
8. Win7 审计把 Vista/2000 就有的 API 当 Win8+（CI 拒绝了一个合法 PE）；又把 subsystem `5.2`（比 Win7 更老，可运行）判为不合法 —— 两处都已修正，并让审计与构建门禁共用同一份清单。
9. x86_64 的 musl 静态 C 路线缺 `crtbeginT.o/crtend.o/libgcc_eh.a`（Alpine 的 `libgcc-static` 只有共享变体）→ C/C++ 改走 glibc cross（实测可运行），musl sysroot 只保留给 Rust。
10. 两次模板构想在第 528 字节（GPT 头 CRC）就分叉：`sfdisk` 每次随机生成**分区 UUID**。钉住之后前 1 MiB 完全一致，剩下的差异只在 ext4 超级块的时间字段（结论与验证方法见 `docs/SUPPLY_CHAIN.md`）。中途加的 `tune2fs -q -T` 是无效调用（tune2fs 没有 `-q`），它让打包在写文件系统之前就退出，于是出现过一次"两次构建字节一致"的假象——这正是必须用真实尺寸做对照的原因。

### 已定位：`start` 报"background VM exited during startup: exit code 1"

现象：`start` 返回 `rc=7`，错误里是
`background VM exited during startup: exit code 1 (unexpected exit status); last message: agent-vm: service running; ...`，
子进程的启动日志只有 librvvm 的 staging 警告与 "service running"，没有 Rust panic；
串口日志在 U-Boot 的 `Hit any key to stop autoboot:  2  1` 处**截断**，Linux 没有继续引导。

根因（本轮直接复现到机制）：**测试脚手架自己把对方的 VM 杀了**。验收脚本在阶段开头执行
`taskkill /IM agent-vm.exe /F`（按映像名杀），而当时有两条链在同一台机器上并发跑
（`chain.sh` 的两个实例 + 一条更早的 `run-all.sh`）。被强杀的正是另一条链刚启动的后台 VM：
退出码 1 是外部 TerminateProcess 的结果，不是本项目任何返回路径（`run` 只会返回 0 或 130，
错误码是 2-10）；串口停在 autoboot 只是因为"杀掉的时候刚好引导到那里"。同一时刻
`rm` 那些工作盘报 `Device or resource busy`，也是同一个原因。

配套的观察（写进 `docs/TROUBLESHOOTING.md`）：停在 autoboot 的 VM 进程**无法被结束**——
`taskkill /F` 与 `Stop-Process -Force` 都返回"没有此进程的实例正在运行"，进程却继续占满一个 CPU
（实测三个这样的进程存活了近 10 小时，累计 CPU 3.3 万秒），并且占着磁盘锁。

处理：验收改为**单条串行链**，每个阶段前用守卫（先 `agent-vm stop`，再确认没有 VM 尺寸的
`agent-vm.exe`，才继续；见 `test/chain.sh` 的 `clean()`）。之前记录的两次偶发失败没有留下时间戳，
但它们都发生在同一台机器上还有另一条验收链在跑的时候，机制一致。**结论：不是启动路径的缺陷；
`start` 的诊断输出（`e8d5fbd`）正是让这件事可读的原因。**

### 发布：v0.3.0（pre-release，后被正式 release 取代）

- tag `v0.3.0` 附注标签在 `590cb87`，由 `release.yml`（手动触发）构建并发布为 **pre-release**。
- 资产：`agent-vm.exe`（5,541,376 字节，CI 构建，SHA-256 `9e66346090f6d34ae4335c51dc7b1b14f84c95e4f4d2ff3cf0880c24e976a01c`）、
  `agent-vm.imports.txt`、`VERIFICATION.md`（本报告）、`RELEASE_NOTES.md`、
  `win7-rvvm-agent-sandbox-0.3.0-source.tar.gz`、`SHA256SUMS`。
- 下载后 `sha256sum -c SHA256SUMS` **五个文件全部 OK**。
- 注意 CI 构建的 PE 与本地验证过的 PE（`a1df7643…`）**字节不同**（工具链环境不同，见
  `docs/SUPPLY_CHAIN.md`），导入表与静态门禁一致；本地那份才是上文所有实测对应的二进制。
- 发布过程本身也暴露并修了一处：`release.yml` 只装 `wine64`，在 ubuntu-24.04 上它已不再带二进制，
  Wine 冒烟门禁以 `winecfg: command not found` 失败（第一次尝试没有产出 release）。现在安装 `wine`
  并且 `command -v wine winecfg` 会提前失败并说明原因。

### 已定位并修复：`stop` 应答了，但来宾不关机

复现（干净启动的 VM，22:48）：`agent-vm stop` → 宿主打印 `agent-vm: poweroff reply: {"ok":true}` →
**600 秒后** `stop_rc=6`；串口里既没有 `agent-control: poweroff requested`，也没有任何 OpenRC 关机迹象。

排除掉的解释，都是实测：

- 来宾的关机路径没问题：在来宾里执行与代理**完全相同**的调用
  （`python3` + `subprocess.run(["/bin/sh","-c","sync; /sbin/poweroff"])`）后，约 5 秒串口就出现
  `The system is going down NOW! → Sent SIGTERM → Requesting system poweroff → reboot: Power down`，
  `/opt/debian-mingw/*` 的 bind 挂载也正常卸载。
- 代理的 stderr 没问题：`/proc/<pid>/fd/2 -> /dev/console`，而它启动时从同一个 fd 打印的
  `agent-control: ready; ...` 确实出现在宿主的串口日志里。
- 不是资源限制：`Threads: 3`、`threads-max 15957`、`ulimit -u 7978`。

定位手段：把 `strace -f -e trace=clone,execve,wait4,reboot` 挂到来宾代理上，再从宿主的私有控制端口
直接发一帧 `{"op":"poweroff"}`。应答回来了（`{"ok":true}`），但**没有任何 `execve`，也没有 `reboot`
系统调用**——动作根本没开始。（trace 里那一串 `clone(...) = 7xx` 只是每个控制连接自己的处理线程。）

根因在同一条连接上读**第二帧**就现形了：

```python
send_ok(stream)
stream.flush()            # socket 没有 flush 方法
threading.Thread(...)     # 永远到不了
```

`stream` 是 socket，**socket 对象没有 `flush`**，所以这里抛 `AttributeError`；它被连接处理的外层捕获，
作为第二帧 `{"ok": false, "error": "'socket' object has no attribute 'flush'"}` 发回——而宿主读完
第一帧的 `{"ok":true}` 就不再看了。于是请求"成功"、动作从未发生、日志一行都没有。在 Linux 上直接运行
同一个代理能复现完全相同的两帧，与 Python 版本无关。

修复分三层：删掉那句不存在的 flush（`send_json` 用 `sendall`，字节已经交给内核，本来就不需要 flush）；
关机命令改为在**收到请求的那个连接里直接起**（`subprocess.Popen`，不等待，也不依赖 daemon 线程）；
日志移到动作之后、并且尽力而为（控制台不排空也不能挡住关机）。`tests/test_guest.py` 加了一条断言
"效果"而不是"应答"的回归测试（`AGENT_CONTROL_POWEROFF` 换成桩命令，测试不会真关机）。

**更正早期记录**：之前写的"优雅关机已打通：`stop` rc=0、220 秒、串口出现完整关机序列"用这份代码
不可能发生——`stream.flush()` 从引入该修复的提交（`ba2e092`）起就在。那段时间前后我还在同一个来宾里
直接跑过 `/sbin/poweroff` 的调试脚本（`test/dbg-poweroff-win.sh`），那次"成功"应当归因于它们。
这正是"看起来通过过"不能当证据的原因，也是现在这条测试断言效果而非应答的理由。

### 已定位并修复：来宾关机后宿主 VM 进程不结束

同一轮里另一个独立缺陷：来宾已经 `reboot: Power down`，宿主的 `agent-vm.exe` 却还在——实例记录按预期
删除了，工作集降到约 12 MB，但有一个线程稳定占满一个核；`taskkill /F` 与 `Stop-Process -Force` 都返回
"没有此进程的实例正在运行"而进程仍然在。更早留下的三个这样的进程在**近 10 小时后仍然存在**，
各自累计 CPU 3.3 万秒。它们仍然持有磁盘锁与全局锁，于是下一次 `start` 报 Busy（退出码 5）。

修复：`run` 路径在虚拟机已释放、锁已归还之后调用 `platform::terminate_self`，Windows 上直接向操作系统
请求结束进程（不再依赖 C 运行时的退出路径）；Unix 仍是普通的 `process::exit`。这条也解释了之前记为
"未解决"的那类噪声：见下。

### 空间回收与连续 20 次启停（未压缩目录，最终交付物）

在 `D:\agent-vm-trim-test`（先用 `compact /u` 去掉目录级压缩；那里的模板副本 `allocated_bytes` 与内容一致，
16 GiB 逻辑 / 10.2 GB 分配）跑 `stability-check.sh`，PE `789eebf3…` + 模板 `bdf031f4…`，完整输出 `out-stability.log`：

| 项 | 实测 |
|---|---|
| 根挂载 | `/dev/nvme0n1p1 on / type ext4 (rw,relatime,discard)` |
| 基线 `agent-fstrim` | `5.7 GiB (6,074,019,840 bytes) trimmed` |
| 宿主文件分配 | 基线 `10,717,440 KiB` → 写入 1 GiB 后 `11,766,080 KiB`（**+1024 MiB**）→ 删除后 `10,717,632 KiB`（**自动回收 1023 MiB**） |
| 结论 | **`discard` 生效，不需要任何定时任务**；随后手动 `agent-fstrim` 只再找到 54.9 MiB 可回收，正好印证上面那条 |
| 优雅关机 | `stop rc=0`，**7 秒**（串口 `The system is going down NOW! → Sent SIGTERM → Sent SIGKILL → Requesting system poweroff → Link is Down → reboot: Power down`） |
| backup → verify → restore → 再开机 | 备份 `backup-1795998390-9664-95c1394de0434abf.img`（逻辑 16 GiB，`sha256=95c1394d…`）；`verify rc=0`、`restore rc=0`、`start-after-restore rc=0`，来宾打印 `restored-boot-ok`，之后再次 `stop rc=0` |
| 连续 20 次 `start/stop` | **`start 失败=0 超过30s=0`**；就绪耗时 16–18 秒（20 次里 12 次是 17 秒），关机 6–8 秒 |
| 每次都检查残留 | **`lingering_vm=no` ×20** —— 关机后来宾进程自己结束，没有留下占锁占核的进程（这是 `platform::terminate_self` 那条修复的直接验证） |

同一件事再用**产品自己的读数**（`inspect --disk` 的 `allocated_bytes`，来自 `GetCompressedFileSizeW`；
`inspect` 按设计拒绝正在被 VM 占用的盘，所以每个采样都在停机状态取——这同时证明效果不依赖设备被关闭）：

| 步骤 | `allocated_bytes` |
|---|---|
| `create` 出 16 GiB 工作盘 | 10,975,444,992 |
| 来宾内写 2 GiB 文件、`sync`、`stop`（rc=0） | 13,122,338,816（**+2,146,893,824**，正好 2 GiB） |
| 来宾内删除该文件、`sync`、`stop`（rc=0） | 10,975,182,848（**自动回收 2,147,155,968**，没有任何 fstrim） |
| 再启动执行 `agent-fstrim` | 报 `5.7 GiB trimmed`，而宿主文件几乎没变（-262 KiB）—— 空洞早已归还，深度回收只是兜底 |

两个说明：①脚本里的 `wait_ready()` 复用了外层循环的变量名 `i`，所以上面 20 行都印成 `cycle 01`，计数以行数为准
（已修，见 `test/README.md` 的脚本说明）；②末尾那句"残留 agent-vm 进程数=5"统计的是**更早**留下的 5 个旧进程
（映像名正好是 `agent-vm.exe`，本轮用的是 `agent-vm-new.exe`），本轮 20 次启停没有新增残留。


### 扩容闭环（`--disk-size-gib 24`，最终交付物）

`create --image agent-template.img --disk work-r7/w.img --disk-size-gib 24` → 宿主打印
`expanded raw disk from 16 to 24 GiB; native guest growpart/resize2fs runs at boot`；启动时**必须同时**给
`start --disk-size-gib 24`（容量是配置，不从文件大小猜——这正是设计里的"拒绝缩小/不自动放大"）。
来宾内实测：`/dev/root 24G 11G 14G 43% /`，`health` 返回 `disk_free_bytes=14,618,275,840`（≈13.6 GiB），
根挂载仍是 `ext4 (rw,relatime,discard)`。也就是说 `agent-growdisk`（`sfdisk` 重放分区表 + `resize2fs`）
在新模板上端到端成立。

### 最终一轮验证（PE `f27538db…` = HEAD `fe6f2e6`，模板 `bdf031f4…`，未压缩目录）

| 项 | 实测 |
|---|---|
| `reboot-check.sh` | **rc=0**。`/sbin/reboot` → **21–28 秒**后 SSH 重新可用，`boot_id` 变化，串口里 `Linux version` 出现 **2 次**；VM 进程、实例记录与磁盘锁全程不变；`health` 返回**新的** `boot_id`；随后 `stop` rc=0，按工作集统计残留 VM 进程 = 0 |
| `stability-check.sh`（`REBOOT=1 CYCLES=10`） | **rc=0**。reboot 45 秒回来；`discard` 仍然成立（写 1 GiB → 宿主 +1024 MiB，删除 → 自动回收 1023 MiB）；`backup→verify→restore→能开机`（`restored-boot-ok`）；10 次启停全部 `lingering_vm=no`，就绪 20–22 秒、关机 8–9 秒（这台机器当时被 5 个修复前遗留的、无法结束的进程占了约 5 个核，见 `docs/TROUBLESHOOTING.md`） |
| `final-check.sh` | **rc=0**（`start` 13–16 秒就绪、22 与 8831 published、curl 200、`stop` rc=0 5 秒） |
| `run-cli-checks.sh` 矩阵 | **PASS=32 / FAIL=1**。`--instance-file`、`ports`、8831 发布这些之前失败的项目现在全部通过（其中两条是矩阵脚本自己的时序缺陷：查得太早、漏了 `--instance-file`，已修） |
| 唯一仍失败的一条 | `restart same disk after stop (lock released)`：`file serial initialization failed for console log work/work2.img.serial.log`。**同样的"停这张盘→再启动这张盘"在独立探测里第一次就被接受**（`probe-timing.sh`：`attempt 1: start accepted`），在 20 次启停里也没有失败过；矩阵是在同一轮里连续"停 A→起 B→停 B→立刻再起 B"，中间还夹着大 I/O，Windows 释放句柄更慢。结论：这是已定位、已缓解（等 PID 退出 + shim 有界重试）、但未彻底消除的时序项，不是锁语义错误。下一轮候选：日志被占时改追加/换名而不是失败 →（后续：那个"改追加"其实是空操作；真正的结论与现在的行为见下一节"串口日志其实从未被截断"） |

**为消除它做的三步**（都有测试或实测）：`stop` 等工作盘锁可再取得（`950b19f`）→ 发现锁先关、日志后关，
改为等**记录的 PID 真的退出**（`566e153`，Windows `OpenProcess`+`GetExitCodeProcess`，POSIX `kill(pid,0)`；
实例记录同时保存工作盘路径 `0720d82`）→ shim 给串口日志的打开加最多 10 秒的有界重试（`fe6f2e6`）。

### 已定位并修复：`--instance-file` 在 `run`/`start` 上被忽略

矩阵里 9b 段的四条失败（`health/ports/stop via --instance-file` 全是 rc=4 "找不到文件"，紧接着的
`start` 又撞 Busy）指向同一个原因：`--disk` 是在解析循环**之后**应用的，而 `RunConfig::set_disk()`
会顺手把 `instance_file`/`ports_file` 改成按盘推导的默认值——所以
`start --disk X --instance-file Y` 把记录写在 `X.instance.json`，而我们随后按用户给的 `Y` 去找。

定点复现（PE `a1df7643…`，两张盘、都用显式实例路径）：

| 步骤 | 结果 |
|---|---|
| `start --disk work-2nd/a.img --instance-file work-2nd/a.json` → `health --instance-file work-2nd/a.json` | **rc=0**（修复前记录会被写到 `a.img.instance.json`） |
| 第二张盘的 `start`（同一时刻） | 按设计被拒：`exit code 5 … another agent-vm instance is already running` |
| `stop --instance-file a.json` | `stopped=true`，**rc=0**；之后按工作集统计 VM 尺寸进程 = 0（锁已归还） |
| `start --disk b.img --instance-file b.json` → `health` | **rc=0**，记录就在指定的 `b.json`，`b.json.ports.json` 同理 |
| `stop --instance-file b.json` | rc=0 |

修复：显式给出的实例路径被保留（`instance_explicit`），两种参数顺序都有单元测试覆盖
（`cli::tests::explicit_instance_file_survives_the_disk_derivation`）。

### 已定位并修复：不带 `--console-log` 时宿主把模拟器错误当成后端故障

CLI 矩阵第一次跑到"启动"就失败：`start` 报 rc=7，`start.log` 里是
`agent-vm[Backend]: file serial initialization failed`——没有路径也没有原因。两处问题：

1. 默认日志是 `logs/serial.log`，空目录里没有 `logs/`，shim 打不开文件。**已修**：
   `RunConfig::prepare_console_log` 在使用文件控制台时创建父目录（单元测试覆盖：创建嵌套目录、
   不创建日志文件本身、stdio 模式不创建）。
2. `agent_serial_file_init` 有两个失败点（打开文件、注册 ns16550a），错误信息都一样。**已修**：
   报错带上具体路径。修完再复现，才看清真正的原因是哪一类：见下。

对照实验（同一目录，三种写法）：删掉 `logs/` 之后，**用默认路径 `start` 成功**——来宾正常引导到
`agent-control: ready`，日志写在 `logs/serial.log`。所以缺目录那条已经解决。矩阵里剩下的失败是
**共享默认路径的固有冲突**：另一个还活着的 VM（被我先前强杀脚本留下的孤儿）占着同一份
`logs/serial.log`，新的 `start` 以 TRUNC 打开它时被 Windows 拒绝（sharing violation）。
这解释了为什么所有其它阶段（显式传 `--console-log <自己目录>/serial.log`）都正常。
结论：这不是"多盘场景请自己传参数"的限制，而是默认值取错了对象。**已改成按工作盘命名**
（`<disk>.serial.log`，与 `.instance.json`/`.ports.json` 同族，`7595e34`），显式 `--console-log` 仍然优先，
两种参数顺序都有测试。改完之后矩阵里那两条无关盘的串口失败消失。

另外这里还澄清了一个使用约定（不是缺陷）：用 `--disk` 显式驱动 CLI 时，`health`/`ports`/`stop`
要么带 `--instance-file`（或 `--instance`），要么走 `agent-vm.ini`——不带参数时它们按设计从 ini 里找
当前 disk。矩阵脚本一开始漏了这点，已按文档写法补上。

### 已实现：来宾 `reboot`（根因与首次验证）

先前记为"未通过"的那项已经修好。根因不在复位信号，而在**固件的加载方式**：
`rvvm_reset_machine(m,true)` 只是把 `power_state` 设成 `RVVM_POWER_RESET` 并唤醒事件循环，真正的处理在
`rvvm_eventloop_tick` 的 else 分支——pause harts → `rvvm_reset_machine_state()`（重置设备、
**从 `machine->fw_file` 重新载入固件**、重置 CPU 状态并跳到 RESET_PC、再 spawn harts）。
我们此前是把内嵌固件字节一次性 `rvvm_write_ram` 进去，`fw_file` 为空，于是复位等于
在第一次引导写脏的内存上重跑固件：harts 确实在跑，但一行输出都没有，宿主也毫无异常
（这正是当时"进程活着、锁还占着、来宾不再前进"的原因）。修法是把内嵌镜像实体化成文件并走
`rvvm_load_firmware`（exe 同目录，不可写则系统临时目录；两处都不行就退回旧的一次性 RAM 拷贝并打印说明），
首次加载与之后每次复位走同一条路径，机器释放时删除该文件（`127932e`、`562d0f4`）。

**Linux 宿主（WSL）上的第一次证据**（`--console stdio`，在串口里发 `reboot`）：
`boots=2 uboot=2 opensbi=2` —— 复位点 `[   91.915329] reboot: Restarting system`，
随后**第二次** OpenSBI、第二次 `U-Boot 2025.01`、第二次 `Linux version 6.18.65` 全部出现。

**Windows 宿主上的正式验证**（PE `2fc1bc86…` + 模板 `bdf031f4…`，`test/reboot-check.sh`，输出 `out-reboot.log`）：

| 检查 | 实测 |
|---|---|
| 第一次引导 | `boots=1`，`boot_id=701302a1-592d-4d70-b414-d91f41f01a5a`，VM pid=27664 |
| 来宾执行 `/sbin/reboot` | **28 秒**后 SSH 重新可用，`boot_id` 变成 `116094d1-3886-43fd-baf1-5847a4d3e832` |
| 二次引导 | 串口里 `Linux version` 出现 **2 次**，第二条横幅带 `[    0.000000]` 起点 |
| VM 进程与锁 | 全程不变（同一 pid，工作集 368 MB），实例记录与磁盘锁都在 |
| `health` | 返回**新的** `boot_id`、`image_release=alpine-3.24.4`、`disk_free_bytes=6,061,391,872` |
| 二次引导里继续干活 | `rebooted-ok kernel=6.18.65 uptime=18.86`（同一命令里的 gcc 编译那步因脚本自身的引号问题失败，不是产品问题；来宾编译由交叉编译阶段覆盖） |
| 复位之后仍能优雅关机 | `stop` → `stopped=true`，**rc=0**；按工作集统计残留 VM 进程 = 0 |

`stability-check.sh` 的 `REBOOT=1` 分支从此可用（本轮的 stability 就是带着它跑的），
`README.md`、`AGENTS.md` 原则 13、`docs/OPERATIONS.md`、`docs/ARCHITECTURE.md` 与 `CHANGELOG.md`
也已改回"支持"并写清依赖条件（需要能写出运行期固件镜像文件，见 `docs/OPERATIONS.md` §1.1）。

### 已定位：早前那些"偶发失败"和一次假的"reboot 成功"都来自并发

`background VM exited during startup: exit code 1`、串口停在 U-Boot autoboot、`rm` 工作盘报
`Device or resource busy`、以及某次 `stop_rc=1`——本轮拿到了共同机制：**两条验收链同时在跑**
（`chain.sh` 的两个实例加一条更早的 `run-all.sh`），而每个阶段开头的 `taskkill /IM agent-vm.exe /F`
按映像名杀进程，把另一条链刚启动的后台 VM（或它的 `stop` 客户端）一起杀掉了。退出码 1 是外部终止的结果，
不是本项目任何返回路径；串口停在 autoboot 只是"被杀时刚好引导到那里"。

同一种并发还制造过一次**假的通过**：那次 stability 记录 `reboot: 7s boot_id A -> B`，看起来来宾复位成功并
重连；但 7 秒不足以跑完一次关机加引导，而当时另一条链的 VM 正好占着宿主的 22 端口——SSH/`health` 连到的是
**别人的来宾**（它的 boot_id 恰好就是那个"B"）。上一节那条真正的 reboot 缺陷，就是这样被掩盖掉的。

处理：验收改成**单条串行链 + 前值守卫**（先 `agent-vm stop`，再确认这个运行目录里没有仍持有的
`agent-vm*` 进程——守卫按**映像路径**数，不按工作集：工作集会因空闲被换出而偏小，也认不出更早遗留、
无法结束的进程，用它判断会既漏报又误报），否则直接中止而不是继续测量；阶段脚本在 SSH 之前先确认
`ports` 里 `0.0.0.0:22 … published` 真的成立（最多等 60 秒，因为来宾里 sshd 在 agent-control 之后才启动），
否则以 rc=3 退出并打印 `ports`。
下面所有启停/复位/空间回收的数字都满足这条前提。



### 已定位并修复：串口日志其实从未被截断，而"日志打不开"不该让 `start` 失败

矩阵里最后一条失败（`restart same disk after stop`）到这一轮才拆开看清。之前写成"真实原因是共享模式"
**只对了一半**：那条修复确实让独立探测 `probe-serial.sh` 从失败变成 `attempt 1: accepted (+17s)`
（14:34 的输出），但同一个二进制重跑矩阵时 9b 仍然失败（14:26 的 `out-cli.log`：32 PASS / 1 FAIL）。
两条当时没看见的事实：

1. **`rvopen(RVFILE_RW | RVFILE_CREAT | RVFILE_TRUNC)` 里的 TRUNC 是被忽略的**：librvvm
   `src/util/blk_io.c` 在有 `CREAT` 时一律走 `OPEN_ALWAYS`，只有不带 `CREAT` 才用 `TRUNCATE_EXISTING`。
   所以每轮启动**不清空**上一轮的日志：新的串口从偏移 0 覆盖上去，旧日志剩下的字节留在文件尾部——
   所谓"本次运行的串口日志"里混着两轮内容。现在先 `RW|TRUNC`（真截断），只有报"文件不存在"时才
   `RW|CREAT`（`797e806`）。上一条"日志被占就改追加"的修补因此是**空操作**（两次调用完全相同），
   这就是它没有改变矩阵结果的原因。
2. **RVVM 只对 `ERROR_SHARING_VIOLATION` 打印 `File is busy`，其它打开失败完全沉默**。失败的
   `start.log` 里没有那行 → 当时不是 sharing violation；但没有任何错误码，所以"句柄没释放"这个假设
   三轮里都无法被证实或否证。现在失败路径带 `OS error <n>` 与尝试次数（同上）。

同时改了语义：**诊断落点不能决定 VM 能不能启动**。有界重试（10 秒）用完后仍打不开请求的日志，
就把这一轮写到 `<请求路径>.<pid>` 并在宿主诊断流里明确说明写到哪；只有两个都失败才仍是 rc=7
（`e2180d0`）。`docs/OPERATIONS.md` §1.1 与 `docs/TROUBLESHOOTING.md` 已同步。

**独立探测的实测**（`test/probe-restart.sh`，PE `a5642b69…` = HEAD `e2180d0`，`D:\agent-vm-r3`）：

| 步骤 | 实测 |
|---|---|
| `create` → `start` → `health` | rc=0，新来宾 `boot_id=6b195d8b…` |
| `stop` | rc=0，**6 秒**；留下 `r.img.serial.log` 19,869 字节 |
| 停下之后系统对这个文件允许什么 | 用 `build-wsl/probe-open.ps1` 逐个试：`Open`/`Truncate` × 五种共享模式**全部 OK**（`Append` 失败是 .NET 的 API 约束，与本产品无关）——那一刻没有任何句柄挡着它 |
| **立刻再 `start` 同一张盘** | **rc=0，12 秒**；`health` 返回**新的** `boot_id=7780f563…` |
| 日志确实是本轮的 | 第二次启动后文件 19,265 字节，`Linux version` 计数 = **1**（截断生效；旧内容没有残留） |
| 收尾 `stop` | rc=0 |

这条探测在矩阵之前就跑通了，说明剩下的不确定性不是"锁语义"或"我们的句柄"，而是**在高 I/O 压力后
Windows 何时把那个文件交出来**。现在这个不确定性不再影响 `start` 的成功与否。

### 已定位并修复：`--ephemeral` 的"超时"根本不是超时

矩阵 9d 段（`start --disk … --ephemeral`）在最终二进制上失败：
`agent-vm[Timeout]: background VM did not report a live control channel in time; it was stopped`。
把文件时间戳排成时间线就知道这不是"来宾慢"，而是**预算用错了对象**：

| 时刻 | 发生了什么 |
|---|---|
| 16:27:3x | `start` 的父进程启动子进程，开始 120 秒验证窗口 |
| ~16:29:33 | 子进程才把整张 16 GiB 工作盘克隆成 `<disk>.ephemeral-<pid>`（`--ephemeral` 的实现就是先复制） |
| 16:29:35 | 串口日志显示来宾已经引导到内核（`OpenSBI v1.6` → `Linux version`，一份完整的引导） |
| 16:29:4x | 120 秒到期 → 父进程判定超时并 `child.kill()` |

两个后果都修了（`ad5202a`）：

1. 需要现场准备盘的启动（`--ephemeral`，或工作盘还不存在）验证预算改为 **600 秒**；已有工作盘的普通启动
   保持 **120 秒**——坏掉的 VM 仍然要快。超时信息现在直接写出预算（`… in {budget} seconds …`），不再说"in time"。
2. 超时路径杀掉子进程之后，会按同一个命名删掉它留下的 `<disk>.ephemeral-<pid>` 与 `.lock`。被强制结束的进程
   不会运行自己的清理，实测那两个孤儿文件（16 GiB 的副本 + 我们告诉用户"不要手工删"的锁）就留在盘边。
   命名收进 `config::ephemeral_path`，父进程与子进程共用一个来源，避免拼写漂移；单元测试覆盖"副本和锁都没了、
   请求的工作盘本身没被碰"。

**修后实测**（PE `9bff7e7c…` = HEAD `ad5202a`，矩阵 9d+10 段单独续跑，`out-clitail.log`）：
**7 PASS / 0 FAIL** —— `ephemeral start`/`health`/`stop` 全部 rc=0，退出后目录里既没有 `.ephemeral-*`
也没有实例记录残留；随后同一条链里完整矩阵从头再跑一遍（见"最终一轮"）。

### 本轮的运行环境（读数字前先看这段）

- 本轮运行目录是 `D:\agent-vm-r3`，它**带目录级 NTFS 压缩**（`Get-Item` 属性里有 `Compressed`；早先的
  `compact /u /s:` 只清除了当时存在的文件，目录标志还在，新建的文件又变回压缩）。因此本轮**不产出任何空间
  口径的数字**；`discard`/`allocated_bytes` 的结论沿用上面在 `D:\agent-vm-trim-test`（真正未压缩）里做的那一轮。
  时间与 PASS/FAIL 类结论不受压缩影响。
- 这台宿主上还有 5 个更早遗留、系统无法结束的 VM 进程（各占一个核，见 `docs/TROUBLESHOOTING.md`），
  它们会让就绪/关机耗时偏慢几个到几十个秒。它们只能靠注销/重启清除，不属于产品缺陷，但本轮所有时间数字
  都带着这个背景。



### 最终一轮（PE `9bff7e7c…` = HEAD `ad5202a`，模板 `bdf031f4…`，真实 RVVM 来宾）

证据文件：`D:\agent-vm-r3\out-cli.log`（完整矩阵）、`out-timing.log`、`out-reboot.log`、`out-final-v10.log`；
本轮更早几段的原始输出保存在工作区 `test/logs-v9-a5642b69/`。

| 项 | 实测 |
|---|---|
| **CLI 契约矩阵（完整一条链）** | **`sh run-cli-checks.sh` rc=0，合计 PASS=44 / FAIL=0**。包括 create/容量与 120% 判定、`backup→verify→restore→reset`、单实例锁与 Busy、`--instance-file`（两种参数顺序）、**同盘 `stop`→立刻 `start`（`restart same disk after stop` rc=0）**、8 条并发连接、64 MiB 长连接完整、UDP 绑定出现在 `ports`、`--ephemeral` 退出后不留副本与实例记录、状态清理三项拒绝 |
| `reboot-check.sh` | **rc=0**。来宾 `/sbin/reboot` → **21 秒**后 SSH 重新可用，`boot_id` `deecda85… → b7e82090…`；串口 `Restarting system` 在 t=16.15 秒，随后出现**第二个** `Linux version`；VM 进程不变（同一 pid 2740，工作集 364 MB），实例记录与两把锁都在；`health` 返回**新的** `boot_id`；二次引导里继续干活（`rebooted-ok kernel=6.18.65 uptime=13.39`、`reboot-cc-ok`，含一次 C 编译）；之后 `stop` **rc=0**，残留 VM 进程 0 |
| `probe-serial.sh`（停这张盘→立刻再起） | **rc=0**。`stop` 6 秒；第二次 `start` **`attempt 1: accepted (+15s)`**，`health` 通、`Linux version` 在日志里计数 = **1**（截断生效，日志只描述这一轮） |
| `final-check.sh` | **rc=0**（就是这一列的 PE `9bff7e7c…`）。`create` → `start` **11 秒**就绪、`tcp 0.0.0.0:22 … published` 与 8831 发布、root SSH 里 `c-ok`/`go-ok`、宿主 `curl` 来宾服务 **200**、`stop` **rc=0、6 秒**。（上一版构建 `a5642b69…` 同一项也是 rc=0：12 秒 / 6 秒） |
| 门禁 | `cargo clippy --all-features --all-targets -- -D warnings` 干净；`cargo test --all-features` **37 项全过**；`sh scripts/check-core.sh` 在 WSL 全过（fmt、core Clippy、37 项 Rust 测试、2 项来宾集成测试）；CI 的 `core` 与 `win7-pe` 在 `5bbb8ea` 上均 success |

### 验收脚本自己的两处缺陷（不是产品问题，都已修）

1. **9d 用 `check` 捕获后台 `start` 的输出**：`start` 生成的 VM 子进程继承着那个管道句柄，所以命令替换
   一直不返回——矩阵在 9d 挂了 **23 分钟**（那台来宾其实是好的：`health`、`ports` 全部正常）。矩阵里本来就有
   为这种情况准备的 `check_bg`（写文件而不是捕获），9d 当初漏用了。
2. **9c 没有等来宾里的 sshd 可达**：紧接在"停盘→再起盘"后面，`$SSH` 起辅助 HTTP 服务时 sshd 还没就绪，
   加上那句被我改成 `|| true`（为了让一条失败不吞掉后面的检查），结果 8 条并发连接变成 **0/8 的假失败**。
   现在两段都有 `wait_ssh`（先确认 `ports` 里 `0.0.0.0:22 … published` 且 SSH 真的应答，最多 60 秒），
   并且**任何被跳过的检查都会显式记一条 FAIL**——静默跳过会被读成"这一段过了"。
3. 同一处还暴露了 `pkill -f "SOCK_DGRAM"` 会匹配到执行它的命令行自己，把 SSH 会话杀掉（ssh 退 255，
   `set -e` 中断整段矩阵）。用 `'SOCK_[D]GRAM'` 规避。

修好之后在同一个 PE（`9bff7e7c…`）上重跑完整矩阵：**`sh run-cli-checks.sh` rc=0，合计 PASS=44 / FAIL=0**
（`out-cli.log`，17:06–17:28）。上面那张表就是以这一条为准；之前 33 PASS / 1 FAIL 的那次保留在
`test/logs-v9-a5642b69/out-cli.log` 里，作为"脚本缺陷会造成什么样的假失败"的证据。

### 发布：v0.3.0（正式）

- tag `v0.3.0`（附注标签）在 **`11c297d`**；`release.yml` 手动触发并显式 `-f prerelease=false`，
  运行 `46392467291` **success**，GitHub 上 `isPrerelease=false`。
- 资产（全部下载后 `sha256sum -c SHA256SUMS` → **五项全部 OK**，副本在工作区 `test/release-assets/`）：
  `agent-vm.exe` 5,548,032 字节（sha-256 `d660b199211f3bd204dfddfff351fe9891fdc6ff3e93afa3b4651e2ec57cc198`）、
  `agent-vm.imports.txt`、`VERIFICATION.md`（就是本报告）、`RELEASE_NOTES.md`、
  `win7-rvvm-agent-sandbox-0.3.0-source.tar.gz`、`SHA256SUMS`。
- 对**发布出来的**二进制做过的检查（不是本地那份）：在这台 Windows 上 `agent-vm.exe --version` 输出
  `agent-vm 0.3.0` / `rvvm=abb3ace…` / `features=rvvm,native-ssh-sftp,transparent-tcp-udp`；
  它的导入表里只有 `ADVAPI32/KERNEL32/USERENV/WS2_32/msvcrt/ntdll`，没有 `ucrt/vcruntime/libgcc_s/libstdc++`，
  也没有被禁的 Win8+ API。
- 需要说清楚的差别：上表所有功能实测对应的本地 PE 是 `9bff7e7c…`（HEAD `ad5202a`）；tag 之后只有 rustfmt
  与文档提交，CI 从 tag 构建的 PE 与本地那份**字节不同**（构建环境不同，见 `docs/SUPPLY_CHAIN.md`），
  语义相同。跨机器不承诺字节级可复现。
- tag 停在 `11c297d`；`main` 上在它之后的提交都只是文档补记（包括这一段本身）。也就是说**发布物里的这份报告
  不含对它自己的这段记录**——这是自我指涉的必然结果，不是漏发。
- 发布说明里保留的那句话仍然成立：**真实 Win7 SP1 上的交互未验证**。

### 环境限制（不是产品缺陷）

- 这台 WSL2 使用 **mirrored 网络模式**。在这上面 `agent-vm-linux` 发布来宾的 22 时始终被拒：`cannot bind host 0.0.0.0:22: Permission denied (os error 13)`——进程 uid 0、`CapEff=000001ffffffffff`、AppArmor 关闭，同时旧模板也一样失败，因此这不是本轮引入的回归，也没有继续在 WSL 上追。**同一份模板与同一个 PE 在 Windows 上发布、SSH、关机全部正常**，所以网络面的结论都以 Windows 为准。普通 Linux 宿主上要注意的仍然是同一条：绑定 <1024 的端口需要 root 或 `CAP_NET_BIND_SERVICE`。
- 完整构建链在 WSL 里跑（内核/RVVM/provisioning/chroot/sysroot/Rust 预置/模板），网络验证与关机在 Windows 上跑。


## 0.3.1（2026-11-30 晚）：来宾能力补齐与两处性能默认值

环境仍然是 Windows 10/11 宿主 + WSL2 构建链 + 真实 RVVM 来宾；运行目录 `D:\agent-vm-r4`（**已用
`compact.exe /u` 清掉目录级压缩标志**，所以这一轮的磁盘 I/O 数字不被压缩开销污染）。

### 固定输入

- 内核：同一份点版本源码按 SHA-256 校验（`c92606f9…`），新增/确认 built-in 的开关：
  `TUN`、`BRIDGE`、`VETH`、`WIREGUARD`、`NF_TABLES`(+inet/ipv4/ipv6/arp)、`NFT_COMPAT/MASQ/CT/LOG/NAT/REJECT/COUNTER`、
  `NF_CONNTRACK`/`NF_NAT`/`NF_NAT_MASQUERADE`、`IP_NF_IPTABLES`/`IP6_NF_IPTABLES`、
  **`NETFILTER_XT_TARGET_MASQUERADE`、`NETFILTER_XT_NAT`** 与容器/防火墙常用的 xt 匹配。
  构建脚本会逐个核对生成出来的 `.config`，缺一个就打印 `MISSING: <符号>`（本轮为空）。`Image` 29,531,136 字节。
  教训记录在 `docs/SUPPLY_CHAIN.md`：`scripts/config --set-val` 对**该版本不存在的符号**是静默无操作的——
  上一轮我写的 `IP_NF_TARGET_MASQUERADE` 在 6.18 已改名，就是这样静默失效的。
- 模板：SHA-256 `d553748e7419e4f107c267dfd6752fbc88bd4eb0ff66afb7ca4575371bc00aab`，16 GiB 逻辑 / 11 GB 分配；
  打包时 `cp: error` 计数必须为 0（rootfs 的 dev/proc/sys 没卸载就会被 `cp -a` 复制进镜像，这是上一轮踩到的）。
  来宾内 `df -h /` 显示已用约 13 GB，其中 **2 GB 是首次启动创建的 swapfile**——它会计入 120% 容量校验用的数。
- 预置清单：248 个包名经 `image/check-packages.py` 对 Alpine v3.24 riscv64 main+community 全部解析通过；
  来宾内 `apk info | wc -l` = **1340**。
- PE：`3434c4097c3c27ec2401fdfab97f5320d5fc5a086136b495ce3776f19f3d1fa0`（5,549,056 字节，HEAD `7e2dbd6`，
  版本串 `0.3.1` 已在二进制里），导入表只有 `ADVAPI32/KERNEL32/USERENV/WS2_32/msvcrt/ntdll`。
- 门禁：`cargo clippy --all-features --all-targets -- -D warnings` 干净；`cargo test --all-features` **39 项全过**。

### 能力实测（`test/caps-check.sh`，真实来宾）

| 检查 | 结果 |
|---|---|
| `ip tuntap add dev tq mode tun` | PASS（0.3.0 里这里是 `open: No such file or directory`） |
| `ip link add type bridge` / `... type veth peer name` | PASS / PASS |
| `ip link add type wireguard` | PASS |
| `nft` 建表 + `type nat hook postrouting` 链 + `masquerade` 规则 | PASS |
| `iptables -t nat -A POSTROUTING -s 10.9.0.0/24 -j MASQUERADE` 并能在 `-t nat -S` 里列出 | PASS（这是本轮补的真实缺口：来宾的 `iptables` 是 nf_tables 后端，之前报 `Extension MASQUERADE revision 0 not supported, missing kernel module?`） |
| 装上 NAT 之后的连通性 | `ping` 网关 / 1.1.1.1 / 宿主 `192.168.0.108` 全部 OK，新的 SSH 会话正常 |
| `sysctl net.ipv4.ip_forward=1`、loop 设备 | PASS |
| swap：第一次启动 | `swapon --show` 有 `/swapfile 2G`，`SwapTotal` 非零 |
| **swap：第二次启动同一张盘** | 仍然启用（0.3.1 开发过程中这里坏过一次：fstab 被 `build-template.sh` 重写，条目丢了） |

### 过程中的一次异常（按不可复现处理，但已加防护）

第一次跑能力检查时，安装 masquerade 规则那条 SSH 连接的**通道停住了**：来宾侧其实已经完成（没有 nft 进程、load 0），
但 ssh 客户端不再收到数据，整个阶段被卡了 8 分钟。之后同样的操作连做三次（含规则安装前后的连通性与新会话）都正常，
所以记为一次不可复现的连接停滞，而不是产品结论。防护措施已加上：`caps-check.sh` 里每条来宾命令都有客户端
`timeout`（读命令 90 秒、就绪探测 30 秒），它再发生也只会让那一条检查失败，不会卡住整条链。

### 两处性能默认值的实测

同一台宿主、同一张工作盘、同一负载（1200 个函数的 C 文件 `gcc -O2 -c`），只改参数：

| rvJIT 每 vCPU 代码缓存 | 编译耗时 |
|---|---|
| 16 MiB（= RVVM 默认，`--jit-cache-mib 0`） | 214,957 ms |
| **32 MiB（0.3.1 的默认）** | **89,177 ms（2.4×）** |
| 64 MiB | 83,462 ms（比 32 再快 7%） |

| 工作盘写入语义 | 384 MiB + `fsync` |
|---|---|
| write-through（默认） | 1,921 ms |
| `--disk-writeback` | 1,613 ms（-16%） |

这组 A/B 是在带这两个开关的 PE `ad6a3153…`（版本号 0.3.0）与上一版模板上测的；0.3.1 的 PE 与模板相对它只多了
版本串和 xt 目标，不影响对比结论。`disk_writeback` 收益有限且代价在"宿主被强杀"时才体现，因此**只作为开关，不改默认**。

### 各阶段结果（`chain23.sh`，一条链按顺序跑，PE `3434c409…` + 模板 `d553748e…`）
| 阶段 | 结果 |
|---|---|
| `caps-check.sh`（能力门槛） | **17 PASS / 1 FAIL**，唯一那条 FAIL 是下面"一次追因"里的连接问题，不是内核缺能力：`create` → 启动 → TUN / bridge / veth / WireGuard 设备能建 → `iptables -t nat -A POSTROUTING … MASQUERADE` 并能读回 → `iptables -L` → `ip_forward` → loop 设备 → swap 第一次启动即启用 → **第二次启动同一张盘仍然启用** 且 fstab 有条目 → 编译链可用（`cc-ok`）。来宾内 `pkgs=1340`、`fs_used=13G`（含 2 GiB swapfile）、`swap_mib=2097148` |
| CLI 契约矩阵 | **`sh run-cli-checks.sh` rc=0，PASS=44 / FAIL=0**（`version reports 0.3.1` 是从 `Cargo.toml` 读的，不再写死） |
| `final-check.sh` | **rc=0**：`start` **13 秒**就绪、22 与 8831 published、来宾内 `c-ok`/`go-ok`、宿主 `curl` 200、`stop` rc=0、**5 秒** |
| `probe-serial.sh`（同盘 stop→start） | **rc=0**：`attempt 1: accepted (+16s)`，`health` 通，日志里 `Linux version` 计数 = 1 |
| `reboot-check.sh` | **rc=0**：`/sbin/reboot` → **20 秒**后 SSH 回来，`boot_id` `3da20fe8… → 879fe8f7…`，`boots=2`（第二次引导横幅带 `[ 0.000000 ]`），二次引导里能干活（`rebooted-ok`、`reboot-cc-ok`），之后 `stop` rc=0、无残留进程 |
| `stability-check.sh`（`CYCLES=3`） | **rc=0**：`backup → verify → restore → 再开机`（`restored-boot-ok`）；3 次启停 `up=13/21/13s down=5/12/6s`，每次 `lingering_vm=no`，`start 失败=0 超过30s=0` |

顺带一个环境测量：同一条矩阵在**带 NTFS 目录压缩**的目录里跑要 ~25 分钟，在去掉压缩标志的 `D:\agent-vm-r4` 里只要 **12 分钟**（第 5 段的大 I/O 是一半以上的时间）。磁盘 I/O 类结论必须在未压缩目录里测，这条已经写进工作区的 `AGENTS.md`。

### 一次追因：加 NAT masquerade 规则会把**当前那条 SSH 连接**打断（未解决，已定位为连接问题）

`caps-check.sh` 里 `nft` 那条检查连续失败，我先怀疑是自己的引号（`nft add chain … "{ type nat …; }"` 经过
ssh 参数传递会散架），于是把它改成"来宾侧脚本走 stdin"的形式——**问题没有消失**，于是把它当作真实行为来测。

用 `nft-probe`（一步一打印）在同一个已启动的来宾里连做两次：

| 次序 | 结果 |
|---|---|
| 第一次 | 打印到 `step 3: masquerade rule` 之后通道不再有任何数据，客户端 90 秒超时（rc=124） |
| 第二次（新会话，同一次启动） | 四步全部完成，`NFT-OK`（规则装上了，也能读回），紧接着 `Connection to 127.0.0.1 closed by remote host.`（rc=255） |

同时另一组证据说明**内核与 netfilter 本身没问题**：

- `masqloop.sh` 在来宾里连做 8 次 `表 → nat 链 → masquerade 规则 → 读回 → 删表`，全部 `rule_rc=0 listed=1`，单次耗时 147–257 ms，那次会话没有断。
- 同一次能力检查里 `iptables -t nat -A POSTROUTING … MASQUERADE` 通过，`iptables -t nat -S` 能列出该规则（走的是同一套 nft/conntrack 内核路径）。
- 装上 NAT 之后从来宾 `ping` 网关 / `1.1.1.1` / 宿主地址都正常，新的 SSH 会话也正常。

所以准确的说法是：**安装 NAT masquerade 规则会间歇性地打断承载该命令的那条既有 TCP 连接**（今天 4 次里 2 次），
规则本身装上了、读得回、来宾网络随后正常。这条我**没有**归因到某个具体原因（候选：模拟 r8169 + 用户态栈在
conntrack 首次介入该流时的行为、或 rvJIT 在这条路径上的偶发停顿），因此**不写成"已解决"**，而是作为 0.3.1 的
已知限制记录在这里，并在 `docs/TROUBLESHOOTING.md` 给出可操作的建议：**从宿主以外连进来的长连接在客户机里
启用 NAT 时可能被重置，改一次连接即可恢复；需要 NAT 的规则尽量用脚本一次跑完而不是逐条交互**。
能力检查里这条检查现在会把输出写进 `$D/nft.out` 并原样打印，不再用 `2>/dev/null` 吞掉原因。


### 发布：v0.3.1（正式）

- tag `v0.3.1`（附注标签）在 **`cfdad44`**；`release.yml` 手动触发 + `-f prerelease=false`，GitHub 上
  **`isPrerelease=false`**。
- 第一次运行**失败在 CI 自己的环境上**，不是产品：`Install build tools and Wine` 这一步 apt 取
  `libwine`/`wine64`/`libxkbregistry0` 时 Ubuntu 镜像返回 `503 Service Unavailable` / `Connection failed`。
  直接重跑失败的那个 job 就成功了（1 分 23 秒，run `46428094941` conclusion=success）。为了让下一次不被镜像
  抖动绊住，main 上随后加了 `Acquire::Retries=5` + 最多三次尝试 + 明确的 `command -v wine winecfg`
  （这个加固不在被发布的 tag 里，属于发布后的提交）。
- 资产（下载后 `sha256sum -c SHA256SUMS` → **五项全部 OK**，副本在工作区 `test/release-assets/`）：
  `agent-vm.exe` 5,549,568 字节（`fb337800e236ee159ab8005e779979cdacb5255d0aadf0331569aba84e12c42a`）、
  `agent-vm.imports.txt`、`VERIFICATION.md`（62,567 字节，就是本报告）、`RELEASE_NOTES.md`、
  `win7-rvvm-agent-sandbox-0.3.1-source.tar.gz`、`SHA256SUMS`。
- 对**发布出来的**二进制做过的检查：在本机 Windows 上 `agent-vm.exe --version` 输出
  `agent-vm 0.3.1` / `rvvm=abb3ace…` / `features=rvvm,native-ssh-sftp,transparent-tcp-udp`；
  导入表只有 `ADVAPI32/KERNEL32/USERENV/WS2_32/msvcrt/ntdll`，没有 `ucrt/vcruntime/libgcc_s/libstdc++`，
  没有被禁的 Win8+ API。
- 差别照旧要说清楚：本轮所有功能实测对应的本地 PE 是 `3434c409…`（5,549,056 字节，HEAD `7e2dbd6`）；
  tag 之后只有文档提交，CI 从 tag 构出的 PE 与本地那份字节不同（环境与版本串之外无代码差别）。
- tag 停在 `cfdad44`，`main` 在它之后只有文档/CI 加固类提交。发布物里的这份报告因此不含对它自己的这段记录。
- 发布说明里保留的那句话仍然成立：**真实 Win7 SP1 上的交互未验证**。

## 0.4.0（2026-12-01 凌晨）：各语言生态一次装全，默认工作盘 24 GiB

环境同前：Windows 10/11 宿主 + WSL2 Ubuntu 构建链 + 真实 RVVM 来宾。**不是真实 Win7 SP1。**
运行目录 `D:\agent-vm-eco`（新建后用 PowerShell 里的 `compact /u` 去掉目录级压缩标志；
`Get-Item` 属性从 `Directory, Compressed` 变成 `Directory` 才算掉——`D:\` 根目录本身带压缩标志，
新目录会继承它，直接 `compact.exe /u` 从 Git Bash 调用会被路径转换吃掉）。

### 固定输入

- 内核与固件不变（`linux-6.18.65`，`fw_payload.bin 2026.01`），本轮没有改任何内核开关。
- 发行版快照不变：Alpine **v3.24** riscv64，TUNA 的 main+community。
- 预置清单：`image/agent-dev-packages.txt` **405 条**，`image/check-packages.py` 对 v3.24 索引全部解析通过；
  新增 `image/agent-npm-packages.txt`（9 条，全局 CLI）与 `image/agent-npm-offline.txt`（51 条，前端库），
  同一个脚本按 `name@version` 的 **tarball URL 逐个 HEAD**，两个 registry（npmjs 与 npmmirror）都验证过。

### 镜像规模（实测，同一条流水线）

| 项 | 值 |
|---|---|
| provisioning 解析并安装 | **2003 个包 / 6131.6 MiB**（0.3.1 是 1340 / 5103.7 MiB）。中间两次分别是 2009（同时带 php84 与 php85）与 2001（去掉重复的 PHP 层），加上 `yq-go` 后是现在这个数 |
| Node 全局 CLI | 9 个，实测版本：eslint 10.16.0、prettier 3.10.1、**tsc 7.0.2**、vite 7.3.8、tsx 4.23.15、nodemon 3.1.14、c8 12.0.0、ncu 23.1.1、http-server 14.1.1；旧一轮的 ts-node 被撤销（清单是唯一真相） |
| Node 离线缓存 | `/root/.npm` 实测 **473 MB**（51 个库连同依赖；Tailwind 钉到 3.4.17 之后比 4.x 少了 lightningcss/oxide 那套原生包） |
| 版本记录 | `/etc/agent-packages.txt`(2003) / `/etc/agent-npm-packages.txt`(9) / `/etc/agent-npm-offline.txt`(51) —— 来宾里实测 `cli=9 offline_list=51 cache=473MiB` |
| 模板文件（最终） | **24 GiB 逻辑 / 13 GB 分配**；`fs_total=24.00 GiB`，**`fs_used=12.47 GiB`**，打包时 `cp: error` 计数 = 0；SHA-256 `7f5608c3f8ea6ba222a9d1e72cdba8ccf5882271f089de1006301a2afa6ee4f0`，复制到 Windows 后两侧哈希逐字节一致（上一版镜像 `21d044d3…` 也做过同样的双端校验，`fs_used=12.45 GiB`） |
| 容量门禁算术 | 工作盘首启再加 2 GiB swapfile → 已用 **14.47 GiB**，120% = **17.36 GiB** > 16 GiB ⇒ 16 GiB 开不了机；24 GiB 通过（`docs/adr/0006`）。来宾里 `df -h /` = `24G 15G 9.6G 60%` |
| PE | `e3056b6e0585138e3b96e595e35375e2636e8eaf022afb3c20646da7aedd1e2c`（5,549,056 字节，HEAD `ff39719`；此后只有清单/文档改动，重新构建出的 PE 字节相同）；本机 `--version` 实测输出 `agent-vm 0.4.0`；导入表只有 `ADVAPI32/KERNEL32/USERENV/WS2_32/msvcrt/ntdll` |
| 门禁 | `cargo clippy --all-features --all-targets -- -D warnings` 干净；`cargo test --all-features` **39 项全过** |

### 完整八段链（`test/chain24.sh`，PE `e3056b6e…` + 模板 `21d044d3…`，即最终镜像的前一版）

| 阶段 | 结果 |
|---|---|
| `ecology-check.sh`（语言生态离线实测） | **69 PASS / 2 FAIL** —— 两条 FAIL 都是脚手架自己的问题（见下面"语言生态实测"），复测已闭合 |
| `caps-check.sh`（能力门槛） | **17 PASS / 1 FAIL**：TUN/bridge/veth/WireGuard、`nft` 与 `iptables -t nat` 的 MASQUERADE、`ip_forward`、loop、编译链，以及 **swap 在第一、第二次启动同一张盘时都启用**（`swap_mib=2097148`）。唯一 FAIL 仍是 0.3.1 记录的那条已知限制（装 NAT 规则会间歇打断承载命令的 SSH 连接），不是内核缺能力。来宾内 `pkgs=2001`、`fs_used=15G` |
| CLI 契约矩阵 | **`sh run-cli-checks.sh` rc=0，PASS=44 / FAIL=0**：`version reports 0.4.0`、无参数首启写出 `disk_size_gib = 24`、`create` 出 24 GiB 盘、`refuse undersized disk`（rc=3）、`inspect` 报 used、backup→verify→restore→reset、单实例锁、`--instance-file` 两种顺序、**同盘 stop→start**、8 条并发、64 MiB 长连接、UDP 映射、`--ephemeral` 不留副本、状态清理 |
| 工具清单（矩阵第 7 段，真实来宾） | `python`/`python3` = 3.14.10，`python-imports` = **all-ok**（60+ 模块一次导入通过），`py3-count` = 551；`php` 与 `php85` 同为 **8.5.13**（只剩一层）+ phpunit 11.5.55；`go` 1.26.11 + golangci-lint 2.5.0 + staticcheck 2026.1 + gotestsum + gojq；`tsc` 7.0.2 + eslint 10.16.0 + prettier 3.10.1 + vite 7.3.8 + c8 + ncu + http-server + esbuild 0.27.1 + pnpm 11.29.0；cargo-audit/deny/nextest + rust-analyzer + just + hyperfine + mdbook + taplo + watchexec；ruby 3.4.13 + rspec 3.13；`gh` 2.97.0、pre-commit 4.6.0、glab、lazygit、datamash 1.9 |
| `final-check.sh` | **rc=0**：`start` **26 秒**就绪（前面刚做过 restore，页缓存是冷的；同脚本在上一轮是 12 秒）、22 与 8831 published、来宾 `c-ok`/`go-ok`、宿主 `curl` **200**、`stop` **8 秒** |
| `cross-check.sh` | **rc=0**：C→Windows PE 通过 `win7-check`（`WaitOnAddress`/`ProcessPrng`/`GetSystemTimePreciseAsFileTime` 仍在被拒清单里）、CMake 工具链文件、C→x86_64 glibc 静态 ELF 在 `qemu-x86_64` 里跑通、Rust→`x86_64-unknown-linux-musl`、Go→linux/windows（`cross-go-ok`）、`agent-cross` chroot 入口正常 |
| `probe-serial.sh`（同盘 stop→start） | **rc=0**：`attempt 1: accepted (+27s)`，`health` 通，日志里 `Linux version` 计数 = 1 |
| `reboot-check.sh` | **rc=0**：`/sbin/reboot` → **36 秒**回来，`boot_id` `2ae266b2… → 5fad045e…`，`boots=2`，二次引导里能干活（`rebooted-ok`、含一次 C 编译的 `reboot-cc-ok`），之后 `stop` rc=0 |
| `stability-check.sh`（CYCLES=2） | **rc=0**：backup（24 GiB 逻辑，`sha256=0c805c29…`）→ `verify rc=0` → `restore rc=0` → `start-after-restore rc=0` → 来宾 `restored-boot-ok`；2 次启停 `up=22/18s`、`down=8/8s`，全部 `lingering_vm=no`，`start 失败=0 超过30s=0` |

同一份 PE 还在上一版模板 `d33e8ac3…`、`21d044d3…` 上跑过同样的链，结论一致（`final` 12 秒 / `stop→start` +15 秒 / `reboot` 28 秒 / stability 2 循环 rc=0 / caps 17 比 1）。两版镜像的差别只有 PHP 层与 npm 缓存内容，不涉及宿主代码。

### 最终镜像上的收敛链（`test/chain25.sh`，PE `e3056b6e…` + 最终模板 `7f5608c3…`）

| 阶段 | 结果 |
|---|---|
| `ecology-check.sh` | **rc=0，73 PASS / 2 FAIL**（两条的定性见"语言生态实测"）；本轮新通过的项：`yq` v4.53.3、`task`→go-task 3.51.1、`lua`→**5.4.8** + `luarocks` 3.12.2、`Image::ExifTool` 模块、离线 `npm install` + `vite build` + `tsc --noEmit` + `vitest run` 全绿 |
| `caps-check.sh` | **17 PASS / 1 FAIL**（同前一条已知限制：NAT 规则间歇打断承载命令的 SSH）。来宾内 `pkgs=2003`、swap 第一/第二次启动都启用 |
| CLI 契约矩阵 | **rc=0，PASS=44 / FAIL=0**（含 `disk_size_gib = 24` 的断言、24 GiB `create`、`refuse undersized disk`、`--instance-file`、同盘 stop→start、并发/长连接/UDP、`--ephemeral`、状态清理） |
| `final-check.sh` | **rc=0**：`start` **22 秒**、22 与 8831 published、来宾 `c-ok`/`go-ok`、宿主 `curl` **200**、`stop` **8 秒** |

**这一轮的链为什么只跑四段（`test/chain25.sh`：eco、caps、cli、final）**：那次镜像改动只有
五个命令名符号链接（`lua`/`luac`/`luarocks`/`busted`/`task`）、加一个 `yq-go`、去掉一个没有可执行入口的
`perl-image-exiftool`；PE 的 SHA-256 与上表那份完全相同（重新构建出的字节一样），而
`cross`/`timing`/`reboot`/`stability` 测的是交叉工具链与宿主的启动、复位、磁盘路径——这三段在同一份 PE 上
已经连着跑过三轮（`d33e8ac3`、`21d044d3`、以及 0.3.1 的 `d553748e`），结论都在上面。镜像内容相关的部分
（语言生态、能力门槛、CLI 契约与工具清单、端到端启动）在最终镜像上重跑，结果接在下面。

### 本轮实测出来的六个缺陷（都已修，不掩盖）

1. **`@vitejs/plugin-react` 与 vite 7 的 peer 冲突**：第一次灌 npm 缓存时 `ERESOLVE` 失败——plugin-react 6.x 只接受
   `vite ^8`，而 vite 8 换用 rolldown，npm 上没有 `linux-riscv64-musl` 的原生绑定（来宾里启动即
   `Cannot find native binding`）。钉到 plugin-react **5.2.0**（peer 允许 vite 7）后解析通过。
   教训写进 `AGENTS.md`：门禁能证明"这个版本存在"，证明不了一套组合能解析。
2. **PHP 层被分成两半**：清单给 `php84` 装扩展，但 `phpunit` 依赖虚拟包 `php`，在 3.24 上解析到 **8.5**——
   实测来宾 `php -v` = 8.5.13 而 mbstring/intl/redis/xdebug 只装在 8.4 上，默认解释器是空壳。整层换成 `php85*`
   （23 个包），并把验收项改成对 `php -m` **逐项要求**，缺一项就 FAIL。
3. **喂给来宾的脚本带 CRLF**：`ecology-guest.sh` 第一次运行输出 0 项检查，真实原因是 ash 收到 `set -u\r`
   直接报 `set: illegal option -`。两个驱动脚本现在都先 `tr -d '\r'` 再交给 `sh -s`。
4. **测试脚本自己的 rc 被管道吃掉**：`out=$(cmd 2>&1 | tail -1); rc=$?` 取到的是 `tail` 的退出码，
   于是失败的检查也会"通过"。已改成先取完整输出再裁，rc 来自命令本身。同时把清单里 `go --version`
   拿不到版本的问题改成 `--version` 失败就退回 `version`（那一列之前是空白，容易被误读成没装）。
5. **Tailwind 4 在这台机器上跑不起来**：来宾里 `vite build` 的真实报错停在
   `node_modules/lightningcss/node/index.js:20` —— Tailwind 4 的核心是 lightningcss（Rust 原生绑定），
   npm 上它只发布 11 个平台，没有 `linux-riscv64`，也没有 WASM 回退；`@tailwindcss/oxide` 虽然带
   `oxide-wasm32-wasi`，整条 v4 管线仍然要 lightningcss。样式链因此钉到 **tailwindcss@3.4.17**
   （纯 JS + postcss/autoprefixer，实测能构建）。同类判断见上面第 1 条：`vite` 钉 7、`next`/`electron` 不装。
6. **`mkdir -p "$W"/{c,cpp,…}` 在来宾里不生效**：BusyBox ash 没有花括号展开，于是只建了一个名字叫
   `{c,cpp,…}` 的目录，后面所有 fixture 写入都失败——一次表现为 17 条"找不到文件"的 FAIL，看起来像
   镜像坏了，其实是脚手架用了 bash 特性。改成显式列目录；这类问题在真机上只能靠"错误信息里带完整路径"
   才看得出是谁的错，所以现在 `run` 会保留最后三行输出。

另外记一条上游差异：`php84-opcache` 存在，**`php85-opcache` 在 v3.24 索引里没有**——
门禁 `image/check-packages.py` 在构建前就把它拦下了（这正是加这个门禁的目的）。

### 语言生态实测（`test/ecology-check.sh` + `ecology-guest.sh`，最终模板 `7f5608c3…`）

一台 VM、一次 SSH 会话里跑完 75 项，**73 PASS / 2 FAIL**（两条 FAIL 见本节末尾）。逐段摘要（都是实际执行过的命令与拿到的输出）：

| 段 | 实测内容 |
|---|---|
| 装机记录 | `apk info` = **2003**；`/etc/agent-npm-packages.txt` 9 条、`/etc/agent-npm-offline.txt` 51 条；`/root/.npm` = **473 MB**；离线 apk 缓存里新包的 `.apk` 命中 49 个 |
| Python | 裸 `python` 与 `python3` 都是 **3.14.10**；一次导入 60+ 个模块（numpy 2.4.6 / scipy 1.17.1 / pandas 3.0.3 / matplotlib 3.10.6 / sklearn 1.5.2 / statsmodels / sympy / networkx / PIL / cv2 / pyarrow / h5py / dask / nltk / shapely / seaborn）；`scipy.linalg.det` 真算出 896.0；matplotlib 用 Agg 出图写入文件；web/db 一次导入（django 5.2.19、fastapi 0.136.1、pydantic 2.12.5、sqlalchemy 2.0.49、psycopg、redis、celery、httpx、boto3、cryptography…）；`nbformat` 写→`validate`→读回 cell；poetry 2.3.3 / twine 6.1.0 / flit_core / installer / build；mypy 1.19.1 / black 26.3.0 / isort / flake8 / pylint / autopep8 / ruff；xdist / hypothesis / tox / coverage / pytest；ipython 9.14.1；sphinx 9.1.0 + mkdocs 1.6.1；**断网下 `python -m venv` 可用**，venv 里 pip 26.2.2 |
| Node | 全局 CLI：eslint 10.16.0、prettier 3.10.1、**tsc 7.0.2**、vite 7.3.8、tsx 4.23.15、nodemon、c8、ncu、http-server、esbuild 0.27.1、pnpm 11.29.0、yarn；**`npm install --offline` 只用缓存装出 134 个包 / 98 个顶层目录**（3 分钟），然后在这个真实项目里 `vite build` 产出 `dist/assets/index-*.js`、`tsc --noEmit` 干净、`vitest run` 1 passed |
| Rust | `rustc`/`cargo` **1.100.1**（预置 rustup，不是发行版的 1.96）；离线 `cargo new`→`cargo run` 跑通；`cargo nextest run` 跑过断言；cargo-audit/deny/edit/nextest、rustfmt、clippy、rust-analyzer、just、hyperfine、mdbook、taplo、watchexec、cbindgen、delta、gitui 都在；`cargo deny/audit` 只验证到"可调用"——它们的 advisory/license 数据库要联网，这点写进文档不装懂 |
| Go | go 1.26.11；离线 `go run`、`go vet` 干净；golangci-lint 2.5.0 真跑；gotestsum / gojq / gopls / staticcheck / delve |
| Ruby / PHP / Lua / Perl | ruby 3.4.13 + Bundler + rspec 3.13（真跑一个 example）；nokogiri/sqlite3/pg/concurrent-ruby/active_support 真加载；`php -m` **逐项要求** mbstring intl gd redis pdo_mysql pdo_pgsql pdo_sqlite zip bcmath gmp sockets sqlite3 curl xml 全齐，`php` 与 `php85` 同为 8.5.13，只有一层（`apk info | grep -c ^php84` = 0），xdebug 可按需加载，phpunit 11.5.55；`lua` → **Lua 5.4.8**，cjson/lpeg/posix/lsqlite3/ossl 真加载，luarocks 3.12.2；perl DBI/JSON/LWP/YAML/Test::More + Mojolicious + `prove` |
| Java | javac/java 21 真编译运行；maven 3.9.16、gradle |
| C/C++/Fortran | gcc/g++/gfortran 15.2.0、clang 22.1.3、ld.lld、mold、cmake、ninja、meson、autoconf/automake/libtool/pkg-config/scons；C++23 `std::print` 编译运行；CMake+Ninja 与 meson+ninja 各真构建一次；cppcheck/bear/include-what-you-use/gcovr/lcov/uncrustify/astyle/cloc/doxygen/dot；gcovr 真出一份覆盖率 |
| 交叉链（不能被本轮弄坏） | mingw `x86_64-w64-mingw32-gcc` 真出 PE 并过 `win7-check`；`WaitOnAddress` 仍然在**链接期**被拒绝；`x86_64-linux-musl-gcc` 出静态 ELF 并能在 `qemu-x86_64` 里跑；`x86_64-linux-gnu-g++` 可用；`agent-cross` 正常 |
| 数据服务与容器 | postgres/psql **18.7**、mysqld/mariadbd、redis 8.8.0、memcached、nginx、sqlite3 3.53.4、pg_config；podman/buildah/skopeo/crun；R 4.6.0 + gnuplot 6.0；**`/etc/run/default/` 里没有多出任何自启服务**（这条是"不牺牲性能"的硬检查） |
| 跨语言工具与命令名 | `gh` 2.97.0、glab 1.100.0、lazygit 0.48.0、tig 2.6.1、pre-commit 4.6.0、shfmt、**yq v4.53.3**（本轮加进来的 `yq-go`）、datamash、hyperfine、just、**task 3.51.1**（`/usr/local/bin/task` → `go-task`）、delta、gitui、fd、bat、fzf、jq、yamllint、check-jsonschema、`sqlite3_analyzer`；`perl -MImage::ExifTool` = 13.55；git-lfs 3.7.1 / svn 1.14.5 / hg 7.2.4 |

两条 FAIL 的定性（都不是镜像缺东西）：

1. `go test + gotestsum`：命令本身成功——独立的复测脚本里 `gotestsum --format short` 返回 `rc=0`，输出是
   `✓ . (172ms)` 与 `DONE 1 tests in 0.172s`，`go test ./...` 也是 `ok e 0.137s`。失败的是我这条检查的
   grep 模式（它按 `PASS|FAIL|ok ` 找，而 gotestsum 新版不这么写）。模式已改。
2. `离线 apk 修复可用`：文档写着"运行期可 `apk fix`"，本轮第一次真跑就不成立。追因见下一小节。

### 离线修复能力：文档的那句话这次被实测否定了，然后修正

在 chroot 里对同一个文件做三次操作（`/usr/lib/lua/5.4/cjson.so`，30688 字节）：

| 做法 | 结果 |
|---|---|
| `rm -f` 之后 `apk fix --no-network lua5.4-cjson` | apk 打印 `WARNING: opening /opt/agent-apk-cache/APKINDEX.tar.gz: UNTRUSTED signature` 与 `(1/1) [APK unavailable, skipped] Reinstalling lua5.4-cjson` → **文件没有回来** |
| `apk fix --no-network --allow-untrusted lua5.4-cjson` | `(1/1) Reinstalling lua5.4-cjson (2.1.0-r12)` + 触发 `luarocks5.4` 的 trigger → **文件回来了**（再 `ls -l` 确认大小一致） |

根因不是缓存缺包（`ls /opt/agent-apk-cache/*.apk` = 2034 个，`apk --no-network info` 能列出 2003 个），而是
`provision-agent-dev.sh` 用 `apk index` 生成的本地索引**没有签名**，`/etc/apk/keys` 里只有 Alpine 官方两把公钥，
所以 apk 认为索引不可信、跳过其中的包。

处理：文档（`docs/OPERATIONS.md` §4.4、`image/README.md`）改成实测可用的写法 `apk fix --no-network --allow-untrusted`，
验收项也用它。**没有**为了去掉这个标志再出一版镜像——正确的做法是在构建期给索引签名（生成密钥对 →
`abuild-sign` → 公钥装进 `/etc/apk/keys`），改动很小但要重跑一整轮验收；它记在 CHANGELOG 的后续项里，
下一轮镜像改动时顺手做掉。

### 发布：v0.4.0（正式）

- tag `v0.4.0` → 提交 `ea53ed2`（注释对象 `bbfc8be`；标签注释重写过一次，第一次因为 shell 的反引号展开丢了一段文字）。
- `release.yml`（`prerelease=false`）run `46529830901`：**success**。六个资产：`agent-vm.exe`（5,549,568 字节，
  `sha256=4e83525d…`）、`agent-vm.imports.txt`、`RELEASE_NOTES.md`、`SHA256SUMS`、`VERIFICATION.md`、
  `win7-rvvm-agent-sandbox-0.4.0-source.tar.gz`。
- 下载全部资产后 `sha256sum -c SHA256SUMS` → **五项全部 OK**；对**发布出来的** `agent-vm.exe` 跑
  `--version` → `agent-vm 0.4.0` + `rvvm=abb3ace2…`。CI 构建的 PE 与本地实测用的 `e3056b6e…` 字节不同
  （构建环境差异，代码相同），这一点与上一版一样如实保留。
- 附件里的 VERIFICATION.md 是从 tag 那次提交构出来的，因此**不含它自己对这次发布的记录**（就是这一段）；
  与 0.3.1 时同样的自我指涉，说清楚比假装没有更好。
- 发布正文之前是 release.yml 里一段与代码分离的固定文案，本轮的改动一条都没进去——已改成
  从 `CHANGELOG.md` 取最新一节 + 一段不变的"验证到什么程度"声明（`4d6107e`），并已把 v0.4.0 的
  正文和 `RELEASE_NOTES.md` 资产按同样方式更正、重算 `SHA256SUMS`、重新下载自校验。

### 本轮没有做、但已经定位清楚的一件事

`apk fix` 想不加 `--allow-untrusted` 就能用，需要在构建期给本地索引签名：生成密钥对 → `abuild-sign` →
公钥装进 `/etc/apk/keys`。改动只有几行，但会让整轮验收重来一遍（镜像变了）。当前状态是
"能力可用、写法要带标志"，文档按实测写清了；下一轮改镜像时顺手做掉。

## 0.4.1（2026-12-01 中午）：把"够不够用"变成实测问题，然后补真实空洞

环境同上：Windows 10/11 宿主 + WSL2 构建链 + 真实 RVVM 来宾；运行目录 `D:\agent-vm-e41`（未压缩）。
**不是真实 Win7 SP1。**

### 固定输入

- 内核、固件、发行版快照都没动（`linux-6.18.65`、`fw_payload.bin 2026.01`、Alpine v3.24 + TUNA）。
- 清单 405 → **457 条**。两道门禁：`image/check-packages.py`（名字与 npm pin）与新增的
  `image/check-resolvable.sh`（在 chroot 里 `apk add --no-cache --simulate` 整套预解析）→
  `resolvable: 457 package names resolve together`。
- Node：9 个全局 CLI 不变；`agent-npm-offline.txt` 51 → **71 条**（express 5、fastify、socket.io、ws、pg、
  ioredis、ajv、yup、dompurify、marked、jest、supertest、chart.js、echarts、d3 + `@types/*`）。

### 镜像规模（实测）

| 项 | 值 |
|---|---|
| provisioning | **2114 个包 / 6401.5 MiB**（0.4.0 是 2003 / 6131.6 MiB；本轮 +111 个包） |
| npm 离线缓存 | `/root/.npm` = **555 MB**（0.4.0 是 473 MB） |
| 模板 | 24 GiB 逻辑，`fs_used` **12.92 GiB**；工作盘 + 2 GiB swap = 14.92 GiB，120% = **17.90 GiB** ≤ 24 GiB ✓ |
| 模板 SHA-256 | `eaef7639584a32a281030d740dcdd24d4c7d56938afb4b435a371f2e9f66e0e6`（WSL 与 Windows 副本逐字节一致） |
| PE | `321b1bc61b76d54a210fd90ef43e3ad37b14e1f822166f8c1553537e5e155c3d`（5,549,056 字节）；本机 `--version` = `agent-vm 0.4.1`；导入表仍是 6 个 Win7 DLL，无 UCRT/VC 运行时 |
| 门禁 | `cargo clippy --all-features --all-targets -- -D warnings` 干净；`cargo test --all-features` **39 项全过** |

### 各阶段结果

| 阶段 | 结果 |
|---|---|
| `ecology-check.sh`（语言生态 75 项 + 新增能力 25 项） | 语言生态那段 **75 PASS / 0 FAIL**；新增能力那段第一次是 23/1（我的 fixture 让 actionlint 找不到 git 项目根），修好 fixture 后用 `eco-new-only.sh` 单独重跑：**25 PASS / 0 FAIL**。下表写的是重跑后的实测 |
| `run-cli-checks.sh`（CLI 契约矩阵） | **rc=0，PASS=44 / FAIL=0**。第 7 段的清单改到独立文件 `guest-inventory.sh`（先 `sh -n` 自检再去 CR），覆盖 130+ 个命令的版本与 `python-imports all-ok (66 modules)` |
| `caps-check.sh`（能力门槛） | **17 PASS / 1 FAIL**，仍是 0.3.1 起记录的已知限制（NAT 规则间歇打断承载命令的 SSH 连接）。来宾内 `total-packages=2114`、swap 在第一/第二次启动都启用 |
| `final-check.sh` | **rc=0**：`start` **12 秒**、22 与 8831 published、来宾 `c-ok`/`go-ok`、宿主 `curl` **200**、`stop` **5 秒** |
| `cross-check.sh` | **rc=0**：C→Windows PE 过 `win7-check`（`WaitOnAddress` 仍链接期失败）、CMake 工具链、x86_64 musl/glibc、Rust musl 目标、Go linux/windows |
| `probe-serial.sh` | **rc=0**：`attempt 1: accepted (+15s)`，日志里 `Linux version` 计数 = 1 |
| `reboot-check.sh` | **rc=0**：**20 秒**回来，`boot_id` 变化，`boots=2`，二次引导里 `rebooted-ok` + `reboot-cc-ok` |
| `stability-check.sh`（CYCLES=2） | **rc=0**：backup（`sha256=9bb0b832…`）→ verify → restore → `restored-boot-ok`；两次启停 `up=13/10s`、`down=5/4s`，全部 `lingering_vm=no` |

### 新增能力的实测（这一节是本轮的重点：不查"包在不在"，查这条路走不走得通）

| 能力 | 来宾里实测 |
|---|---|
| clang 的 ASan | `==6708==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x000bca650034`（0.4.0 里连链接都过不去） |
| clang 的 UBSan | `ub.c:1:39: runtime error: division by zero` |
| GCC 的 sanitizer | **不可用，且不是我们能改的**：这个发行版的 `gcc` 包里根本没有 `libasan`/`libubsan`（`.apk` 内 0 处匹配），链接报 `cannot find -lasan`。文档写清"要 sanitizer 用 clang" |
| clang + OpenMP | 用盘上已有的 libgomp：`clang -fopenmp=libgomp -I"$(gcc -print-file-name=include)"` 编译并运行成功。**没有**装 `openmp` 包——它要额外带 37 MiB 的第二套 LLVM 运行时（`llvm18-libs`），不划算 |
| Catch2 3 / doctest | `All tests passed (1 assertion in 1 test case)` / `[doctest] Status: SUCCESS!` |
| POCO | `poco-json=42`（pkg-config 的 `PocoJSON`） |
| ASio | 真的 bind 到一个临时端口：`asio-ok port=39067` |
| inja / rapidjson / cereal / msgpack | 四个 header-only 库各自编译并运行（分开编译：把它们塞进同一个 TU 会因 rapidjson 与 nlohmann 的 `GenericObject` 冲突而失败——这是真实约束，记在这里） |
| RocksDB | C API 写读一遍：`rocksdb=v`（11.x 的 `rocksdb_put/get` 要显式传读写选项） |
| nlopt | 无导数优化收敛到 `x=(3.00,-2.00) min=0.000` |
| GLPK | 单纯形解 max 3x+2y → `glpk z=11.0`（注意默认是 min，必须 `glp_set_obj_dir(GLP_MAX)`——我第一版就栽在这） |
| FLINT | `fmpz_gcd(2^61-1, 2^43-1) = 1`，与 2^gcd(61,43)-1 一致 |
| udunits2 | `2 km = 2000 m` |
| cython | `.pyx` → C → `.o` 三步都产出（`hello.c`、`hello.o`） |
| Python 科学链 | `xarray` 数组求和=15、`gdal` 写 TIFF 并读回、`reportlab` 出 PDF、textual/orjson/zstandard/lz4/brotli/fakeredis/pytest_benchmark 一次导入 |
| ast-grep / actionlint | ast-grep 按规则命中 `console.log(...)`；actionlint 对一个干净 workflow 返回 0，对故意写坏的（`runx:`）**报错退出** |
| 诊断 | `iostat` 出表、`mtr --report` 出报告、`iperf3 3.20`、`socat` 传了一段文本 |
| Node 新层 | 离线 `npm install --offline` 装出 504 个包 / 379 个顶层目录（2 分钟），并用 ajv 编译校验一个 schema：`node-ajv= true` |
| 离线自修复 | **签名索引生效**：来宾里 `apk fix --no-network lua5.4-cjson`（不带任何标志）把删掉的 `.so` 修回来了 |

### 这一轮里我自己犯的、值得记下来的错

1. 清单里两组互斥（`libc++` ↔ GNU `libunwind-dev`、`py3-brotlipy` ↔ `py3-brotli`）——名字门禁查不出来。
   于是新增 `image/check-resolvable.sh`，并在构建脚本里作为预解析步骤。
2. 我写的 C/C++ 片段有 7 处 API 用错（POCO 的 `Var::extract<int>`、RocksDB 新签名、`nlopt_add_min_objective`、
   `GLP_BD`/缺 `glp_set_obj_dir`、`fmpz_printf`、udunits 的类型、clang OpenMP 的 include glob）。
   改法：在构建 chroot（同一个 rootfs、同一套编译器）里对着真实头文件试，秒级；不要用来宾反复试（40 分钟级）。
3. 矩阵里的工具清单原本是嵌在一个单引号字符串里的多行脚本：一处 `${VAR// /,}`（bash 扩展，ash 不认）就让整个第 7 段
   以"root SSH 登录失败"的形式炸掉。已改成独立文件 `test/guest-inventory.sh` + 先 `sh -n` 自检。
4. **不要在阶段执行中覆盖它自己的脚本**：chain26 的矩阵就是这么炸的（bash 按偏移重读文件）。
5. 试验残留会跟着 rootfs 进模板：一次手动 `abuild-keygen` 生成的公钥留在 `/etc/apk/keys`，被打包进了一版模板。
   provisioning 现在会清掉不属于任何包、也不是仓库里那把的密钥。

### 本轮没有做、下一轮该做的

- 本地 apk 索引现在签名了（`image/keys/agent-vm-repo.rsa{,.pub}`），所以 `apk fix` 不再需要 `--allow-untrusted`。
  0.4.0 及更早的镜像仍然需要——文档按版本写清了两种写法。
- Go module cache（实测 12 个常用模块 = 1.0 GB）与 cargo registry（16 个 crate = 400 MB）没有预置：
  这是"离线装新依赖"最大的结构性空缺，等有明确负载再按清单定向做。
- `libc++` 需要 `llvm-libunwind`，与清单里的 GNU `libunwind-dev` 互斥；要换就得整体换并重新验收。

## 0.5.0（2026-12-19）：全部固定输入升到 2026-12 最新版 + 交付包

环境同上：Windows 10/11 宿主 + WSL2 构建链 + 真实 RVVM 来宾；运行目录 `D:\Code\Rust\Win7 Linux虚拟机\work-050`（未压缩）。
**不是真实 Win7 SP1。** 这一轮没有改任何运行期语义（命令行、配置、网络、默认 24 GiB、reboot、swap 都不变），
只把固定输入升到最新版并修掉升级暴露的兼容问题；WSL 的 `/root/work` 在 12-06 被清空，所以整条流水线是从零重建的。

### 固定输入（全部换成新值，见 `docs/SUPPLY_CHAIN.md`）

| 输入 | 0.4.1 | 0.5.0 |
|---|---|---|
| Alpine minirootfs | 3.24.4 riscv64 | **3.25.1 riscv64**（`a063c755…`） |
| Linux 内核 | 6.18.65 | **6.18.68**（仍在 6.18 LTS 线；TUNA 尚未同步，走 `cdn.kernel.org`） |
| RVVM | `abb3ace2…` | **`0056633b…`**（2026-12-15 master） |
| LLVM-MinGW | 20261117 | **20261215**（clang 23.1.8，`39779934…`） |
| Rust nightly | nightly-2026-11-28 | **nightly-2026-12-18**（1.102.0-nightly） |
| Rust stable（预置） | 1.100.1 | 1.100.1 |
| GitHub Actions | checkout@v4 / upload-artifact@v4 | **@v7 / @v7** |
| Alpine 版本化包名 | clang22/lld22/llvm22、openjdk21-jdk、lua5.4 | **clang23/lld23/llvm23**（23.1.6）、**openjdk25-jdk**（25.0.5）、**lua5.5**（5.5.1） |
| npm 全局 CLI（9） | eslint 10.16.0 / prettier 3.10.1 / typescript 7.0.2 / tsx 4.23.15 | **10.17.0 / 3.10.3 / 7.1.2 / 4.23.16**（其余不变） |
| npm 前端/后端库（71） | — | 32 项升到最新；vite 7.3.8 / plugin-react 5.2.0 / tailwindcss 3.4.19 / **sass 1.109.0** 仍钉住 |

`image/check-packages.py`（v3.25 索引）：**458 条** apk 包名 + 9 + 71 条 npm pin 全部解析成功。
`image/check-resolvable.sh`：`resolvable: 458 package names resolve together`（1 秒）。
`scripts/check-core.sh`：`cargo fmt --check`、core clippy、39 项 Rust 测试（`cargo test --all-features` 也是 39 项通过）、
`tests/test_guest.py`、`py_compile`、shell 语法全过；`cargo clippy --all-features --all-targets -- -D warnings` 在 nightly-2026-12-18 上零告警。
内核 `.config` 门禁（13 个必需开关全部 `=y`）通过。

### 镜像规模（实测）

| 项 | 值 |
|---|---|
| provisioning（第一次，未含 exiftool） | 2115 个包 / 7051.5 MiB |
| provisioning（最终，加 exiftool） | **2117 个包 / 7071.6 MiB**（0.4.1 是 2114 / 6401.5） |
| npm 离线缓存 | **503 MB**（0.4.1 是 555 MB；sass 2→1 与依赖更新后变小） |
| rootfs | 14 GB（`du -sh`） |
| 模板 | 24 GiB 逻辑；ext4 已用 **13.80 GiB**（6290944−2672487 块 × 4096）；+2 GiB swap = 15.80 GiB；120% = **18.96 GiB ≤ 24 GiB ✓** |
| 模板 SHA-256 | `d13ae7cbbf6df4dffd941cefef3c0a92a57ffbc37b6778a7afe5cff8116ef595`（WSL 侧与 Windows 侧各算一次，一致） |
| PE SHA-256 | `0335846f9c324852cb713a85528c73dee066af6203c95256ce6d684bab14a1b1`（5,549,568 字节；导入表 6 个 Win7 DLL：ADVAPI32/KERNEL32/USERENV/WS2_32/msvcrt/ntdll）。这是打了下面第 5 条 RVVM utf8 补丁之后重建的 PE；补丁前的第一次构建是 `c404ec26…` |

### 升级暴露的问题（都已修掉，最终模板是在修复后重建的）

1. **sass 2.1.0 让整层 npm 离线缓存 ERESOLVE**：`vite@7.3.8` 的 `peerOptional sass@^1.70.0` 与 `sass@2.1.0` 冲突，
   第一次 provisioning 在灌缓存时直接失败（`Found: sass@2.1.0 / Could not resolve dependency: peerOptional sass@"^1.70.0" from vite@7.3.8`）。
   sass 2.x 虽是纯 JS，但 vite 7 未声明兼容 → **sass 回退到 1.x 最新的 1.109.0**（同 0.4.0 的 plugin-react 6 教训：钉版本要连 peer 一起看）。
2. **`Image::ExifTool` 模块不见了**：0.4.x 的模块是别的包顺带拉进来的，Alpine 3.25 里没人拉了（eco 实测 FAIL）。
   3.25 把 exiftool 拆成独立包 `exiftool`（依赖 `perl-image-exiftool`，提供 `/usr/bin/exiftool`）→ 清单显式加上 `exiftool`，
   现在 CLI（13.68）与模块都可用。
3. **fakeredis 2.36.0 在 Python 3.14 + redis-py 8.2 上构造即崩**：`_get_args_to_warn` 对闭包里的 builtin
   `method_descriptor` 取 `__closure__` → `AttributeError`。上游 fakeredis 2.41 已删掉该函数，但 Alpine 3.25 与 edge
   都还是 2.36.0 → `provision-agent-dev.sh` 在 apk 安装后打一行兼容补丁
   （`closure = getattr(method, "__closure__", None)`）；等发行版升到 ≥2.41 后补丁自动跳过。实测补丁后
   `fakeredis.FakeStrictRedis()` 可读写（`py-new-ok v`），并在未打补丁的副本上单独验证过补丁逻辑。
4. **验收脚本的 header-only 超时**：GCC 15 + inja 3.5 / nlohmann-json 让 4 个 header-only 编译在 RVVM JIT 下超过 300 秒
   （chroot 原生实测 27+3+6+10=46 秒；RVVM 约慢 6 倍）。是检查阈值太紧不是产品缺陷 → `ecology-new.sh` 这一条改用 `run_to 900`。
5. **RVVM 的 UTF-8 解码掩码 bug（交付包冒烟测试实测触发）**：在 `交付包/` 目录里第一次跑 `agent-vm.exe start` 报
   `Cannot open serial log \?\D:\...\交付包\diskgent-vm.img.serial.log: open failed with OS error 3`。
   根因在上游 `src/util/utils.h` 的 `utf8_decode_code_point`：3 字节序列的第二字节、4 字节序列的第三字节掩码写成
   `0x1F`（应为 `0x3F`）。续字节带 `0x20` 位的字符（`交` U+4EA4 = `E4 BA A4`、`付` U+4ED8 = `E4 BB 98`）被解成别的码点，
   `utf8_to_utf16()` 给出不存在的路径，`rvopen()` 返回 `ERROR_PATH_NOT_FOUND (3)`；`虚拟机` 三个字恰好不触发，所以
   0.4.x 在 `D:\...\Win7 Linux虚拟机\...` 下一直没暴露。上游 master 仍有此 bug → `scripts/build-rvvm.sh` 解包后幂等
   打两处 token 替换（revision 标记 `transparent-v3`），重建 RVVM（linux+windows）与 PE。修复后在 `交付包/` 实测：
   `start rc=0`、22 端口发布、`ssh -i root-key.pem root@127.0.0.1` 得到 `riscv64 3.25.1 kernel=6.18.68`、`stop rc=0`。
   （用 llvm-mingw 编了一个复刻 `utf8_to_utf16` 的小程序在 Windows 上定位：`交付包` 的 UTF-16 变成 `䚤䛘包`，对照 `虚拟机` 正常。）

### 最终产物上的验收（PE `0335846f…` + 模板 `d13ae7cb…`，2026-12-19 深夜）

| 阶段 | 结果 |
|---|---|
| `final-check.sh` | **rc=0**：start 16s、health `alpine-3.25.1`、root SSH、工具链（gcc 15.2.0 / clang 23.1.6 / rustc 1.100.1 / go 1.27.5 / python 3.14.11 / node 26.15.1 / java 25.0.5.1 / maven 3.10.1 / podman 6.2.1 / debootstrap 1.0.142）、来宾编译 C/Go、8831 端口发布、优雅关机 8s |
| `ecology-check.sh` | **ECO-SUMMARY pass=75 fail=0；NEW-SUMMARY pass=100 fail=0**（75 项语言生态 + 25 项新增能力；0.4.1 是 75/0 + 25/0） |
| `caps-check.sh` | **17 PASS / 1 FAIL** —— 仍是 0.3.1 起记录的那条已知限制（`nftables 表+nat链+masquerade` 会间歇打断承载命令的 SSH 连接）；`pkgs=2117 fs_used=16G swap_mib=2097148`，swap 第二次启动仍启用 |
| `run-cli-checks.sh` | **rc=0，44 PASS / 0 FAIL**（版本断言 `agent-vm 0.5.0`） |
| `cross-check.sh` | rc=0：C/C++→Win7 PE + `win7-check`、WaitOnAddress 链接期失败、CMake 工具链、x86_64 glibc/musl + qemu 自检、Rust 三条路线、Go 交叉、chroot 入口 |
| `probe-serial.sh` | rc=0：同盘 stop→start 被接受（+20s），第二次启动串口里 `Linux version` 只有 1 条 |
| `reboot-check.sh` | rc=0：来宾 `reboot` 28s 后二次引导（boot_id 变化、boots=2），之后仍能优雅关机 |
| `stability-check.sh` | rc=0：discard 生效（写 1 GiB 删后自动回收 1023 MiB；`agent-fstrim` 再收 104 MiB）、backup→verify→restore→`restored-boot-ok`、2 次启停 up=17/16s down=7/5s、残留 VM 进程 0 |

> 这一遍 `caps` 与 `stability` 第一次跑时被**宿主上的外部干扰**打断：另一个工具（codex）在 08:14 与 09:00 两次拉起 WSL，
> 镜像网络模式下 WSL 的 sshd 占住了宿主 0.0.0.0:22，guest 的 22 发布变成 `host-port-conflict-retrying`，测试里的 SSH 连到
> WSL 的 sshd 上（ED25519 主机密钥 + `Permission denied (publickey,password)`）。产品行为符合设计（冲突只影响发布，WSL 退出后
> 自动重新绑定）；关掉 WSL 后这两段各自重跑：`caps` 17/1（同上）、`stability` rc=0（上表数字来自重跑）。
> 其余六段在同一对产物上一遍通过。

### 交付包（工作区 `交付包/`）

`agent-vm.exe`、`agent-template.img`、`agent-vm.ini`（4 vCPU / 4096 MiB / 24 GiB / jit_cache_mib 64 / `key = root-key.pem`）、
`root-key.pem`（即 `test/id_ed25519`，与模板内置 root 公钥配对）、`README.md`。共 5 个文件，没有别的。

开箱即用冒烟测试就在 `交付包/` 目录本身做（用它自带的 `agent-vm.ini`，第一次启动从模板在 `disk/agent-vm.img` 建工作盘）：
`agent-vm.exe start` → 22 端口 `published` → `ssh -i root-key.pem root@127.0.0.1` 输出 `riscv64 3.25.1 kernel=6.18.68` →
`agent-vm.exe stop` rc=0。之后删掉运行期产生的 `disk/`、`agent-vm.global.lock` 并把被程序改写成绝对路径的 `agent-vm.ini`
恢复为相对路径（首次建盘时程序会把 `[paths] disk` 回写成绝对路径，这是产品行为）。

### 没做/没变

- 真实 Win7 SP1 的交互仍未验证（开发机是 Win10/11）。
- 已知限制同 0.4.1：caps 的 NAT 规则 SSH 中断；Go module cache 与 cargo registry 仍未预置；`libc++` 未支持。
- 内核留在 6.18 LTS 线（7.3.9 是当前 stable，但按 ADR 0001 不跟 mainline）。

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
  ⚠️ **这一条已在 0.3.0 增补里更正**：`guest/agent-control` 的 poweroff 分支里有 `stream.flush()`（socket 没有这个方法），请求从来宾代理那里返回 `{"ok":true}` 之后就中止了，控制通道从未真正触发过关机。当时观察到的关机来自同期直接在来宾里执行 `/sbin/poweroff` 的调试脚本。修复与证据见上文"已定位并修复：`stop` 应答了，但来宾不关机"。
- **已发布端口的连接立刻断开**的根因是 Windows 特有的 socket 语义：监听套接字设为非阻塞后 `accept()` 返回的连接也继承非阻塞，`io::copy` 立刻以 WouldBlock 结束（Linux 不继承，所以同一代码在 WSL 正常）。修复是把这些连接改回阻塞模式（`329b458`）。修复后：带内置公钥的 root SSH 登录成功、来宾内 `gcc` 编译运行 `c-ok`、`go run` 输出 `go-ok`、来宾 `python3 -m http.server 8831` 被自动发布且宿主 `curl` 得到 200、`ports` 同时列出 22 与 8831。
- **端口冲突不再破坏来宾**：`1960c0c` 起，宿主端口占用只记录为 `host-port-conflict-retrying` 并每两秒重试绑定，不再停止来宾服务（旧行为会让 22 永久不可发布，也就失去了进入虚拟机的唯一入口）。Linux 集成测试改为断言"冲突期间来宾服务存活、宿主端口空出后自动发布"。
- 一次 `start` 遇到过 U-Boot 停在 `Hit any key to stop autoboot` 而不继续引导（串口日志只有 78 行，来宾未启动，`stop` 因此报无控制通道）。未能稳定复现，怀疑与后台进程的 stdin 指向 NUL 时固件控制台读到幻影按键有关；处理方向是给非交互启动禁用串口输入或延长引导延迟。同时 `329b458`/`ecbffc0` 保证未通过验证的 `start` 不再留下无人管理的僵尸 VM。
  ⚠️ **更正**：根因是并发的验收脚本用 `taskkill /IM agent-vm.exe /F` 互相杀掉刚启动的后台 VM（见"已定位：`start` 报 background VM exited…"）。不是固件读到了幻影按键；那个"停在 autoboot"正是"被杀时刚好引导到那里"。
- `--console stdio` 的 stdin 先被 U-Boot 消耗：管道输入会打断 autoboot 并被当作 U-Boot 命令解析，已在 `docs/OPERATIONS.md` 说明。
- 在 Git Bash + 含中文的工作目录里，不带 `--instance` 的 `ports`/`health` 拼出了畸形路径（`\?\D:/\/Code/...`）并失败；带 `--instance` 正常。需要在原生 cmd.exe 下复现确认是否为产品缺陷。
- 自动化脚本把 `start` 的输出做命令替换捕获时会一直不返回（后台 VM 进程持有继承来的管道句柄）；脚本改为不捕获后正常。

仍未验证：真实 Win7 SP1 机器上的任何交互（双击、控制台、强杀恢复、关机耗时）。`discard`/`agent-fstrim`
的效果是在本机（Windows 10/11 + NTFS，未压缩目录）实测的，见"空间回收与连续 20 次启停"；长时运行、
多实例并发压力、UDP 客户端被误识别为服务的歧义（只有集成测试覆盖）仍未做真实场景验证。

## 已通过

- 钉版 `nightly-2026-11-28` 下 core／all-features Clippy `-D warnings` 和 37 项 Rust 单元／集成测试
  （`cargo test --all-features`，含本轮新增的三条回归：`stop` 的进程存活判定、"只读句柄不挡写"、
  "被杀掉的 `--ephemeral` 子进程不留副本与锁"）。
- exe 同目录配置首次生成（2 vCPU／2048 MiB／8 GiB）、空启动路径拒绝、image/disk 决策和命令行覆盖。
- 新建工作盘按配置扩容、已有盘显式扩容、拒绝缩小，以及同进程锁路径回归。
- 容量检查按真实 MBR/GPT 分区偏移和真实 mkfs.ext4 超级块核对；已用空间 120% 与失败清理有回归。
- 全局单实例锁拒绝重复 VM，释放后可重新获取；UDP 客户端映射主动关闭和空闲回收。
- 固定 LLVM-MinGW 下完整 Win7 PE 构建通过，约 5.3 MiB；只导入 Win7 系统 DLL，未命中禁止的 Win8+ API。
- 来宾 `reboot` 的复位路径已实测通过（见"已实现并实测通过：来宾 `reboot`"）。需要说明的是：早先那次"源码审查认为上游会自己复位并继续跑"的结论本身没错，错在我们没有给 librvvm 可重载的固件文件（`machine->fw_file` 为空），所以复位在脏内存上重跑。现在两者都对上了。
- 原生 TCP/UDP 数据面：宿主发布器、私有控制通道、来宾代理、实际 echo 客户端往返。
- 来宾 loopback 服务发现和隧道。
- 宿主端口冲突：只停掉那一个服务的**发布**，不停来宾服务本身、不终止 VM；冲突记录可查（`ports` 显示
  `host-port-conflict-retrying`），宿主端口空出来后自动重新绑定。
- JSON 控制帧、Unicode 和二进制分块测试。
- 磁盘锁、稀疏克隆、备份、恢复和重置核心测试。
- Python 代理语法、Shell 脚本语法和 `git diff --check`。
- Windows 开发机上 `sh scripts/check-core.sh` 完整通过：`git diff --check`、`cargo fmt --check`、core Clippy `-D warnings` 和 23 项 Rust 测试。该机的 `python3` 是 Store 占位程序（退出码 49），脚本改为探测可用解释器后使用 `python`；来宾集成测试因缺少 procfs 明确跳过，仍由 CI 的 Linux `core` 作业实际执行。
- 固定 RVVM 源码构建，完整 Linux `--all-features` 编译、测试和最终 `agent-vm` 可执行文件链接。
- 最终 CLI `--version` 和 `--help` 实际运行。

修复：上游 RVVM 静态-only 对象清单遗漏 `elf_load`，导致最终 bin 出现 `bin_objcopy` 未定义；构建现在生成完整对象集合并检查归档。

## 尚未验证

按 0.3.0 增补之后实际剩下的口子：

- **真实 Win7 SP1 上的交互**：这一条在 2026-12-20 被填上（0.5.0 的交付物，`docs/field-reports/2026-12-20-win7-sp1-x64.md`），
  并在 2026-12-21 用 0.5.1 的 exe 在同一家机器上复测过（`docs/field-reports/2026-12-21-win7-sp1-x64-retest.md`：
  29 项验收判据与 12 项端到端全过）。除此之外这台开发机仍是 Windows 10/11 + WSL2，双击控制台、强杀后的恢复、
  关机耗时、驱动与 JIT 内存表现的主要证据来自那台真机，其余仍来自 Win10/11。
- 来宾 `reboot` 的**控制台侧**行为：后台服务与锁在复位后保持不变已经实测，但"双击 exe 打开的控制台在复位后
  自动重连"这条仍然只在早期版本上做过、本轮没有在真实 Windows 桌面上复测；异常停机（强杀）后的
  stale 记录回收也没有单独做实验，只由 `backup→restore→能开机` 与连续启停间接覆盖。
- **长时间运行与多实例并发压力**：连续启停做了 20 轮，跨小时/跨天的运行、多张工作盘并行没有测。
- **UDP 客户端被误识别为服务**的歧义只由集成测试覆盖，没有 Windows 侧的真实场景验证。
- **Rust → Win7 tier-3 目标在来宾内的构建耗时**：路线本身可用（预置 nightly + `rust-src` + `-Z build-std`），
  但在模拟硬件上编译整个 std 很慢，本轮没有拿到稳定的时间数字（见交叉编译一节的说明）。
- 跨机器的字节级可复现（CI 与本地构建的 PE 不保证一致）；模板的字节级复现明确不成立，见
  `docs/SUPPLY_CHAIN.md` 的"可复现性"。

## 0.5.1（2026-12-20）：真实 Win7 验收之后的宿主侧修复

这台开发机仍然是 Windows 10/11 + WSL2。不同的是：**这一轮有一份真机验收**——用户在另一台
Windows 7 旗舰版 6.1.7601 SP1 x64（i7-12700、64 GiB）上跑完 0.5.0 的交付包并把报告交回来，原文收录在
`docs/field-reports/2026-12-20-win7-sp1-x64.md`。那份报告验证的是 **0.5.0** 的交付物；0.5.1 修的是它列出的缺陷。

### 真机验收已经证明了什么（0.5.0 的交付物，摘录）

| 场景 | 实测 |
|---|---|
| 首次启动（删工作盘，经 explorer 拉起，等价双击） | 12 s 内从模板建出工作盘，28.4 s 后 root SSH 可登录 |
| `start` / `stop` / `ports` / `health` / `inspect` / `backup` / `verify` / `reset` / `create` | 全部可用；退出码语义 0/2/4/5/7 与本文一致 |
| 关闭控制台窗口不关机；来宾 `reboot`（18.9 s 回来、`boot_id` 改变）；来宾 `poweroff`（7.3–7.6 s）；强杀后恢复（12.3 s，ext4 journal recovery complete，落盘标记存活） | 成立 |
| SSH / SFTP（OpenSSH 9.9p1 + paramiko 5.0） | 密钥认证成功 → `Subsystem sftp internal-sftp` → 上传下载字节一致 |
| 工具链与两条交叉编译路线 | 与交付 README 一致；`x86_64-w64-mingw32-gcc` 产物 `win7-check` ok 且**拷回那台 Win7 直接运行成功**；`x86_64-linux-musl-gcc` 只作为 Rust 的链接驱动 |
| PE 静态 | 6 个 Win7 DLL / 229 个函数，`MajorSubsystemVersion 6 / MinorSubsystemVersion 0`，Win8+ API 命中 0 |
| 缺陷 | 1 个崩溃类（§7.1）＋ 6 类文档不符／易用性（§7.2–§7.7） |

### 0.5.1 的固定输入

`image/`、`guest/`、内核与预置清单都没有动，所以**没有重建模板**：模板仍是 0.5.0 的那一份
`agent-template.img`，SHA-256 `d13ae7cbbf6df4dffd941cefef3c0a92a57ffbc37b6778a7afe5cff8116ef595`
（24 GiB 逻辑，`guest_fs_used_bytes=14,821,199,872` = 13.80 GiB，120% 门限 17,785,439,847 ≤ 24 GiB ✓）。
交付包的 24 GiB 母本与工作盘都没有换。

PE：LLVM-MinGW 20261215 + Rust `nightly-2026-12-18` + RVVM `0056633b…`（含 `utf8_decode_code_point`
掩码补丁），`agent-vm.exe` **5,558,784** 字节，SHA-256
`82ffd9053b39a77d5b4c891c64d21cb57e753ed77347a4faf4c6381a478c9dbf`，导入表仍然只有
`KERNEL32 / msvcrt / WS2_32 / ntdll / ADVAPI32 / USERENV` 六个 DLL。与 0.5.0 的导入表逐项对比，本轮**只多了一个
符号**：`GetHandleInformation`（`GetFullPathNameW`、`GetStdHandle`、`SetStdHandle`、`SetHandleInformation`、
`GetModuleHandleW`、`SetUnhandledExceptionFilter`、`WriteFile`、`ExitProcess` 早就在表里，是运行库自己用的），
而它从 Windows XP 起就有；`build-win7.sh` 的 Win8+ API 扫描命中 0。

### 本轮实际执行过的门禁

| 门禁 | 结果 |
|---|---|
| `scripts/check-core.sh`（WSL：包名门禁、`cargo fmt --check`、clippy `-D warnings`、Rust 测试、`tests/test_guest.py` 真跑） | 通过（`test/logs-0.5.1/wsl-build/core-gate.log`） |
| `cargo clippy --all-features --all-targets`、`cargo test --all-features`（WSL，真实 RVVM 链接） | 通过 |
| `scripts/build-rvvm.sh windows` + `scripts/build-win7.sh`（PE 与导入扫描） | 通过 |
| Windows 本机 `cargo test --no-default-features` | **42 passed / 0 failed**，含本轮新加的 verbatim 路径读回、配置保持相对 `disk`、启动日志回退名、`absolute_path` |
| `agent-vm crash-probe`（Windows 本机，同一个二进制） | 输出 `agent-vm[Backend]: unhandled exception 0xc0000005 access=read address=0x10 image_offset=0x263d3`，退出码 **7**；连跑三次完全一致（这个偏移就是探针那条读取指令在本镜像里的位置，可以在真机上直接对照） |
| `test/report-checks.py`（验收报告 §10 的判据，0.5.1 PE，Python 作父进程，含"先删工作盘再首启"的真实流程） | **29 PASS / 0 FAIL**（原始输出 `test/logs-0.5.1/report.out`：`start` 的调用方立刻被放走、二次 `start` 给出 `a VM is already running for … (pid …)` 且 rc=5、`inspect` 的运行时拒绝消息、`crash-probe` 的 rc=7 与那行诊断、`run` 在外部 `stop` 之后以 **130** 结束、配置回写不是 verbatim 形式） |
| `test/run-cli-checks.sh`（CLI 契约矩阵，完整一条链） | **合计 PASS=44 / FAIL=0**（`test/logs-0.5.1/cli.out`）：版本与帮助、无参数首启只生成同目录配置、缺 image/disk 拒绝、`create` 与 120% 容量拒绝、`inspect` 报告 used、`backup→verify`（错哈希 rc=8）`→restore→reset`、单实例锁 Busy、`--instance-file` 三种调用、**同盘 `stop` 后立刻 `start`**、8 条并发连接、64 MiB 长连接字节完整、来宾 UDP 绑定出现在 `ports`、`--ephemeral` 退出后不留副本、状态清理三项拒绝（rc=4）；第 7 段的来宾工具链与自启服务审计逐项打印在 `test/logs-0.5.1/cli.out`（除主编译器外还确认了 R 4.6.2、gnuplot 6.0.6、gdb 16.3、lldb 23.1.6、valgrind 3.25.1、cppcheck 2.22.0、bear 4.2.4、doxygen 1.18.0、qemu-user 11.1.4、uv 0.13.17、ruff 0.16.10、pipx 1.18.16、PHP 8.5.14） |
| `work-051/dlv/交付包/` 的目录形状冒烟（硬链接模板 + 交付 ini + 交付私钥，0.5.1 PE） | **rc=0**（`test/logs-0.5.1/delivery-smoke.out`）：首启 50 s 内 `started=true`，`0.0.0.0:22 published`，root SSH 进来宾（`6.18.68` / `alpine-3.25.1`，`df` 显示 24G 盘已用 16G），`stop` 5 s，运行产物全部落在 `disk/` 里，首启后配置回写成 `disk = "disk/agent-vm.img"`。这 50 s 是"从模板新建 24 GiB 工作盘"那一段，同一流程在本轮另一条链测到 19 s、在那台真机测到 12 s：它随宿主的磁盘状态变化，不是控制面的固定开销 |
| `test/final-check.sh`（端到端主验证，0.5.1 PE + 0.5.0 模板，Windows 本机） | **rc=0**：`create` 出 24 GiB 工作盘 → `start` 19 s 内返回并确认控制通道 → `health`（`image_release=alpine-3.25.1`、`disk_free_bytes=8,782,204,928`）→ root SSH（`KERNEL=6.18.68`）→ 预置工具链（GCC 15.2.0 / Clang 23.1.6 / rustc 1.100.1 / go1.27.5 / Python 3.14.11 / Node 26.15.1 / OpenJDK 25.0.5.1 / Maven 3.10.1 / podman 6.2.1 / debootstrap 1.0.142）→ 来宾编译运行 C 与 Go → 来宾 8831 发布到宿主（`host_to_guest_8831=200`，`ports` 同时列出 `0.0.0.0:22` 与 `127.0.0.1:8831`）→ `stop` 5 s，串口出现完整关机序列（SIGTERM→SIGKILL→poweroff→Link down→`reboot: Power down`），结束后宿主侧 agent-vm 进程数 0。原始输出 `test/logs-0.5.1/final.out` |

### 逐条修掉的缺陷与证据

| 报告条目 | 处理 | 证据 |
|---|---|---|
| §7.1 CLI 被 Python 拉起时 `0xC0000005`、零输出 | 根因未证实；加了两层：未处理异常先写诊断再按 7 退出；启动时把 NULL/INVALID 的标准句柄换成真的 `NUL` | 本机 60 种启动组合（`close_fds` × stdio 形态 × `DETACHED`/`NEW_CONSOLE`/`NO_WINDOW`/`NEW_GROUP`）都没复现 → 那一台机器特有的问题；`crash-probe` 与 `report-checks.py` 让下一次真机运行直接给出 `image_offset` |
| §7.2 `inspect` 在运行时不可用 | 行为不变（运行中的 VM 独占这张盘），消息改为说明怎么做 | `report-checks`：`agent-vm[Busy]: disk is in use: …; inspect describes a work disk the VM is not using - stop it first (agent-vm stop), or inspect a backup copy`，rc=5 |
| §7.3 交付 README 把 musl 交叉编译器并列成可用路线 | 交付 README 按 `docs/CROSS-BUILD.md` §6 写清边界；那份文档补上真机看到的链接错误原文 | 对照 §6 与交付 README |
| §7.4 `start` 驻留 + 二次 start 的提示 | 后台子进程不再继承调用方标准句柄；二次 start 先查实例记录里的 pid | 修前：`communicate()` 60 s 超时但 `poll()` 已是 0（管道被孙进程握着）；修后：`start` 立即返回 rc=0，二次 start 给 `a VM is already running for … (pid …)` rc=5 |
| §7.5 文档数字不符（子系统 6.1、15–16 GB、2114 包、README 工具表） | 全部按实测更正 | `guest/win7-check` 的门限是 `>63`，实测 PE 是 6.0；`docs/BUILD.md` 改成 458 条 → 2117 包 / 7071.6 MiB 与两种占盘口径；README 的工具版本改用真机在来宾里读出来的那一组 |
| §7.6 `reset` 保留旧盘没写、ini 被写成 `"\\?\D:\…"` | 手册与交付 README 写清 `pre-reset` 副本；路径改走 `GetFullPathNameW` 规范化，写回仍是相对配置目录的写法，读回时还原旧写法 | 同一个目录里的对照：0.5.0 的 exe 写回 `disk = "\\\\?\\D:\\…"`，0.5.1 写回 `disk = disk/agent-vm.img`；`report-checks` 两条断言；`settings::tests` 两条测试 |
| §7.7 交付包没有校验清单 | 交付包带 `SHA256SUMS`（四件文件 + 构建提交与日期） | 见交付包 |
| 易用性：第一次接触没有入口 | `--help` 补 FIRST USE / `version` / 退出码表 / `crash-probe` | `report-checks` 检查 `--help` 的内容 |

### 发布（v0.5.1，2026-12-21 00:00）

标签 `v0.5.1` 指向 `df5e7a8`（与 `69a4644` 之间只有文档与工作流文件的差别，`src/`、`csrc/`、`image/`、`guest/`、
`Cargo.*` 都没变），`release.yml` 手动触发、`prerelease=false`，十二个步骤全部 `success`，正式 release 带六个资产
（exe／imports／RELEASE_NOTES／SHA256SUMS／VERIFICATION／source.tar.gz）。

CI 的 Wine win7 冒烟门禁这一轮真的跑了两条新检查，原始日志里是：

```
agent-vm 0.5.1
health under a parent process: rc=4
crash-probe: rc=7
agent-vm[Backend]: unhandled exception 0xc0000005 access=read address=0x10 image_offset=0x263d3
```

也就是说：以 `cmd.exe` 为父进程、带重定向句柄地调用 `health` 得到 4（不是崩溃），崩溃报告路径在另一套 Win32
实现上给出同一个偏移——这不能证明 §7.1 的根因，但证明"崩溃一定会留下一行可定位的诊断"这条机制本身不依赖本机。

发布的 PE 由 CI 构建：5,559,808 字节，SHA-256 `4ddae4c2fa3581c40b00070045f79b1b01ecb410699ecffe98e84d5615b6522f`；
交付包里那一支由本地 WSL 构建：5,558,784 字节 / `82ffd905…`。**两者不承诺字节一致**（既有约定）。对发布的这一支
下载后实测：`--version` 输出 `agent-vm 0.5.1`，导入表只有 `KERNEL32 / msvcrt / WS2_32 / ntdll / ADVAPI32 / USERENV`，
`MajorSubsystemVersion 6 / MinorSubsystemVersion 0`（`test/release-assets/v0.5.1/`）。

### 真机复测（2026-12-21，同一台 Windows 7 SP1 x64）

发布之后回到那台机器上重跑了一遍：同一份模板（在那台机器上算出 `d13ae7cb…`，与这边的逐字节相同，所以 24 GiB 没有传）、
换成 0.5.1 的 `agent-vm.exe`（传过去之后在那台机器上再算一次：`82ffd905…` ✓）。过程与全部数字写在
`docs/field-reports/2026-12-21-win7-sp1-x64-retest.md`，这里是要点：

| 复测 | 结果 |
|---|---|
| `test/report-checks.py`（那份验收报告的判据，Python 作父进程，先删工作盘再首启） | **PASS 29 / FAIL 0**（原始输出 `test/logs-0.5.1/real-machine-run2.log`） |
| §7.4 那一条的两半 | `start` **11.8 s** 返回（0.5.0 下同一件事让调用方等了 14 m 51 s）；二次 `start` 回答 `a VM is already running for … (pid 4520)`，rc=5 |
| §7.2 | 运行中 `inspect` 给出那条可操作的消息（rc=5）；`stop` 之后 `inspect` 正常出数（`allocated_bytes=14,620,557,312`、`guest_fs_used_bytes=16,968,724,480`） |
| §7.6 | 首启之后 ini 里是 `disk = "disk/agent-vm.img"`，没有 `\\?\`；两条断言 PASS |
| §7.1 那一类崩溃 | **108 种启动形态**（`close_fds` × stdin × stdout × 创建标志）全部实测，`0xC0000005` 一个也没有（`test/logs-0.5.1/real-machine-probe.log`）；`agent-vm crash-probe` 在那台机器上给出 `rc=7` 与 `image_offset=0x263d3`——与开发机上同一个偏移，说明"崩溃一定留下可定位的一行"不依赖本机 |
| 端到端 12 项（`test/real-machine-check.py`） | **PASS 12 / FAIL 0**：22 发布、paramiko + 交付私钥的 root SSH、来宾里 `uname -r 6.18.68` / `alpine-3.25.1` / `nproc 4`、离线工具链逐项应答、1 MiB SFTP 往返字节一致、`x86_64-w64-mingw32-gcc` 产物 `win7-check ok`、来宾 8831 服务在宿主得到 200、`stop` 6.3 s、之后 `health` rc=4 |
| 交付目录 | 六个文件，哈希逐个对上；测试后清掉了 `disk/`、`*.lock`、`report-work/`，并把 `agent-vm.ini` 还原成交付内容 |

复测本身也暴露了三条**方法**上的事实（不是产品缺陷，已写进那份报告与 `AGENTS.md`）：那台机器的 `sshd` 服务占着宿主 22，
所以测来宾的 22 之前要 `sc stop sshd`；停这个服务会带走 `Start-Process` 起的子进程（第一次尝试死在这里），能活下来的是
`wmic process call create`；服务停着时那边只剩 135/139/445 开着，所以链路自带 HTTP 进度标记和一个定时的 `sc start sshd` 兜底。

### 仍未证实的

- **§7.1 的根因**。修的是"无声"与两个可信的诱因（继承的句柄、退化的标准句柄、`\\?\`+非 ASCII 的路径形态），不是已证明的
  那一处代码。0.5.1 在那台机器上跑不出那次崩溃（29 项判据 + 108 种形态），这排除了"必然复现"，但没有指出原因；如果它
  以后再出现，会留下 `image_offset=`，可以直接在本镜像里定位到函数。
- 那份报告自己列的未覆盖项照旧：跨天运行、多张工作盘并行、Xshell/Xftp/PuTTY 等第三方客户端、
  来宾 `reboot` 时控制台自动重连、Rust → Win7 tier-3 目标的构建耗时。
- 本轮没有重跑 `caps-check.sh` / `stability-check.sh` / `cross-check.sh` / `ecology-check.sh`：0.5.1 没有动 `image/`、
  `guest/`、内核与预置清单，那几条沿用 0.5.0 轮的结论。

旧版 0.1.0 的 Linux/Wine 验收证据不能自动证明 0.2.0 之后的控制面与网络架构。需要新模板和目标环境继续执行这些门禁。


