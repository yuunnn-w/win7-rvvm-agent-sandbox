# AGENTS.md

本项目目标是“像普通 Linux 主机一样工作的纯 VM”，不是沙箱策略框架或自定义 Agent 工具集。

## 设计原则

1. 用户日常操作通过原生 SSH、SFTP、SCP 和来宾 Linux 完成，不经过项目代理解释业务命令或文件。
2. root 登录后使用 Linux 原生权限，不恢复 `/workspace`、用户白名单、环境白名单或任务目录限制。
3. 默认用户态 NAT；不桥接、不要求宿主 TAP 驱动、不要求在路由器中配置设备。
4. 来宾 TCP 监听和未连接 UDP 绑定自动发布到宿主同 IPv4 地址／端口，包括来宾 loopback。
5. 私有控制通道只负责健康检查、关机、socket 枚举和透明数据转发，不实现 shell、SFTP、任务或归档协议。
6. 宿主端口冲突只影响对应来宾服务的**发布**，不终止 VM，也不停止来宾进程本身。记录错误并通过 `ports` 暴露，宿主端口空出来后自动重新绑定。
7. 不重新引入任务 supervisor、自定义 tar 传输、libssh2 客户端、主机指纹文件或 TOFU 流程。
8. 保留工作盘排他锁、模板不隐式覆盖和 `reset --yes`；它们是数据一致性保护，不是来宾权限边界。
9. 硬件优先级为显式命令行 > agent-vm.ini > 内置默认值。不要在盘内增加隐藏硬件元数据。
10. 无参数首次运行只生成同目录配置；没有 image/disk 时拒绝启动；已有 disk 优先，缺失 disk 才需要 image 创建。
11. 配置相对路径以配置目录为基准；仅镜像时在 exe 的 disk/ 下派生工作盘并回写 disk。
12. 新模板使用 GPT；旧 MBR 兼容。raw 扩容由 Linux sfdisk/growpart/resize2fs 消费（Alpine 的 gptfdisk 不提供 sgdisk），不在宿主实现私有分区逻辑。
13. 无参数控制台与后台服务分离，已有 VM 只附加 root SSH；poweroff 退出控制台，reboot 复用 RVVM 原生复位并重连。
    复位要能回来，前提是固件走 `rvvm_load_firmware`（librvvm 的 `rvvm_reset_machine_state` 只从 `machine->fw_file`
    重载冷启动镜像）；只把字节一次性写进来宾 RAM 的话，第二次引导是在脏内存上重跑，会卡住不出声。
    这条约束在 `src/engine/rvvm.rs` 的注释里，删掉它就等于删掉 reboot。
14. 全局锁＋工作盘锁禁止双 VM，强杀后不删除锁；只信任通过控制通道验证的实例记录。不能保证强杀时未落盘数据。
15. 启动容量必须 >= raw／文件系统逻辑容量和 ext4 实际已用空间的 120%，按 MBR/GPT 分区偏移检查。
16. 实际验证必须区分 core、真实代理、完整 RVVM 链接、真实来宾、Wine 和真实 Win7。
17. 部署机完全断网：来宾需要的编译器、语言运行时、库与常用服务必须在模板里装全，运行期不依赖任何网络安装。扩展生态只能增加磁盘占用，不能增加开机自启服务或常驻进程——那才是性能代价。
18. musl 来宾不能直接 exec chroot 里的 glibc 程序：交叉工具链一律通过 `chroot-tool` 包装（按 `$0` 选程序）＋ `agent-chroot-prepare` 的同路径 bind 访问。chroot 只提供编译器与目标运行时，构建系统用来宾原生的 make/cmake/ninja。
19. 空间回收只有一条自动路径：根挂载带 `discard`（内核命令行 `rootflags=discard`）。`agent-fstrim` 是手动深度回收，不排程、不启服务。

## 代码结构

```text
src/cli.rs              CLI 与实例／磁盘命令
src/config.rs           网络开关、硬件、控制台和实例路径
src/settings.rs         exe 同目录 agent-vm.ini、默认 2 vCPU/2 GiB/24 GiB
src/control.rs          本地控制／隧道帧
src/json.rs             无依赖 JSON
src/publisher.rs        服务发现后的宿主 TCP/UDP 发布器
src/instance.rs         start/stop/ports 的本地状态
src/disk.rs             稀疏克隆、备份、恢复、重置
src/engine/rvvm.rs      唯一 RVVM FFI 生命周期所有者
src/platform/           Win32/Unix 文件锁、稀疏和 TRIM
csrc/rvvm_shim.c        RVVM 板卡、NVMe、串口和私有控制端口
 guest/agent-control    来宾 socket 枚举、控制与数据代理（唯一项目代理）
 guest/win7-check       对生成的 PE 做 Windows 7 导入审计（禁用 API/运行时清单与 build-win7.sh 保持一致）
 guest/agent-cross      打开交叉工具链 chroot（不运行任何服务）
 guest/agent-chroot-prepare 把宿主目录以同一路径 bind 进 chroot
 guest/chroot-tool      按 $0 选择 chroot 内程序，让包装命令保持普通名字
 image/build-mingw-chroot.sh 构建期生成 Debian riscv64 chroot，提供 mingw-w64 交叉链
 image/build-x86-linux-sysroot.sh 解出 x86_64 Linux 的 musl/glibc sysroot 并安装 clang 包装命令
 image/preseed-rustup.py 构建期预置 Rust 工具链、rust-src 与交叉目标 std
```

`guest/agent-control` 是 root 系统服务，因为发现所有用户的 socket 和处理端口冲突需要它；它**不是 SSH 登录路径**。普通 SSH/SFTP 从来宾 sshd 直接进入 Linux，不经过该代理。

来宾可以交叉编译两类产物：Windows（Debian chroot 里的 MinGW-w64 + `win7-check` 审计）与
x86_64 Linux（自带的 clang23/lld23 + 预置 sysroot，musl 静态或 glibc 动态）。chroot 与
sysroot 只在构建期出现，不提供任何服务或守护进程；用法见 `docs/CROSS-BUILD.md`，
Windows 目标的规则见 `docs/WIN7-COMPAT.md`，为什么这样分层（包括明确不做的 32 位与
嵌入式）见 `docs/adr/0005-cross-compile-topology.md`。内核线、发行版、默认容量与
端口冲突语义的取舍在 `docs/adr/`。

## 验证

```sh
sh scripts/check-core.sh
cargo test --no-default-features -- --test-threads=1
python3 tests/test_guest.py -v
python3 image/check-packages.py
```

`tests/test_guest.py` 需要 Linux procfs（`/proc/net/tcp`、`/proc/*/fd`、`boot_id`），在其他平台自动跳过；CI 的 core 作业必须实际执行它。`check-core.sh` 会探测可用的解释器，因为 Windows 的 `python3` 只是 Store 占位程序。
`image/check-packages.py` 需要网络（下载 Alpine 官方 riscv64 索引）：预置清单里任何失效包名都会在这里失败，而不是拖到模板构建时。改 `image/agent-dev-packages.txt` 必须跑它。
它同样校验两份 npm 清单（`agent-npm-packages.txt` 全局 CLI、`agent-npm-offline.txt` 前端库缓存），按 `name@version` 的 tarball URL 逐个 HEAD。

**名字门禁证明不了"一套清单能一起装"。** 还要跑 `image/check-resolvable.sh`（在配好仓库的 riscv64 环境里
`apk add --no-cache --simulate` 整份清单）。0.4.1 就是靠它才不再浪费构建：`libc++` 要 llvm-libunwind，
与清单里的 GNU `libunwind-dev` 互斥；`py3-brotlipy` 与 aiohttp 依赖的 `py3-brotli` 互斥。
构建脚本（`build-wsl/build-041.sh` 这类）在 K1 之前先跑它，两秒就能拒绝。
另外：`provision-agent-dev.sh` 现在会给离线仓库的索引签名（密钥在 `image/keys/`），所以构建脚本要把
`image/keys/agent-vm-repo.rsa{,.pub}` 复制进 `$ROOTFS/tmp/`，否则它会打印 WARNING 并留下未签名索引。
**门禁能证明"这个版本存在"，证明不了"这套组合能解析"**：0.4.0 第一次构建就是在灌缓存时 ERESOLVE 失败——
`@vitejs/plugin-react` 6.x 的 peer 只接受 vite ^8，而 vite 8 在 riscv64 上没有 rolldown 原生绑定。
所以钉版本时要连带 peer 一起看，冲突会在 provisioning 里 loudly 失败（`set -eu`），不会被吞掉。

真机验收的纪律（本轮踩过）：一台宿主上**同时只跑一个 VM**，脚本串行执行；结束 VM 只用
`agent-vm stop`，不要用 `taskkill /IM agent-vm.exe /F`——按映像名杀会杀掉别的脚本刚启动的后台 VM，
表现成 `start` 的 "exit code 1"，而已关机的来宾进程在 Windows 上可能结束不了（仍占着一个核和锁）。
统计进程残留要按工作集判断（>100 MB 才是 VM 进程），`tasklist` 的 CSV 列带千位分隔符，按字符串匹配会漏。
`tests/test_guest.py` 里 poweroff 的断言针对"效果"（桩命令是否被执行），不针对"应答"——真实缺陷正是
应答 `{"ok":true}` 而什么都没发生。

`check-core.sh` 只编 no-default-features，**不能证明 `--all-features` 能编译**：`src/engine/` 的代码在特性后面
（本轮就是在完整构建里才发现 `backend()` 收 `&str` 的类型错误）。改过 `engine`/`csrc`/`platform::windows`
之后必须跑一次带 `rvvm` 的构建，CI 的 `win7-pe` 作业也会做。

改过 **内核开关、`image/` 或 `guest/`** 之后，光跑 CLI 矩阵不够：能力门槛是 `test/caps-check.sh`
（TUN/bridge/veth/WireGuard、`nft` 与 `iptables -t nat` 的 MASQUERADE、swap 在**第二次**启动同一张盘时仍启用）。
0.3.1 就是靠它抓到两处"文档说开了、来宾里其实没有"的：模块写了 `=m` 而镜像没有 `/lib/modules`，
以及 provisioning 写的 fstab 被 `build-template.sh` 重写丢掉。验收脚本里每条来宾命令都要带客户端 `timeout`
（一次 masquerade 规则安装把 SSH 通道卡了 8 分钟，整条链停住）。

**喂给来宾的脚本必须去掉 CR**。这些文件在 Windows 上编辑，常见行尾是 CRLF；宿主侧的 bash 能容忍，
BusyBox ash 对 `set -u\r` 直接报 `set: illegal option -`，表现是"整个来宾脚本 0 项检查"而不是错误。
0.4.0 的 `test/ecology-check.sh` 与 `run-cli-checks.sh` 因此都先把脚本 `tr -d '\r'` 再交给 `sh -s`。
判断行尾别用 `grep -c $'\r'`（Git Bash 里它会退化成匹配字母 r），用 `od -c 文件 | head`。

完整 RVVM 需要 `RVVM_DIR`、`RVVM_LIB_DIR`、`AGENT_VM_FIRMWARE`：

```sh
cargo clippy --all-features --all-targets -- -D warnings
cargo test --all-features
cargo build --all-features
```

只构建测试目标不足以证明最终 bin 可链接。若当前挂载点不可执行，可将 `CARGO_TARGET_DIR` 指向本地可执行目录；这属于测试环境设置，不应写入项目配置。

在 Git Bash 里调 `wsl.exe bash -c '…'` 时，**单引号也挡不住 `$name` 被吞掉**：脚本里的变量会展开成空串，
`sha256sum $F` 给出空串哈希、`cargo` 找不到、`echo "rc=$?"` 永远打印 0。带 `$` 的门禁一律写成脚本文件，
用 `wsl.exe bash -s < 脚本` 喂进去（本轮的 `CLIPPY_RC=0` 就是这样骗过我的）。

## 构建注意

- Rust 固定 `nightly-2026-12-18`；Win7 使用 `x86_64-win7-windows-gnu` 和 `-Z build-std`。
- 真正的构建在 WSL 的独立克隆里跑。**先 `git fetch <本地仓库> main && git reset --hard FETCH_HEAD`，构建完再确认被测二进制里
  有这条改动的字符串**（`strings agent-vm.exe | grep '<新加的日志文本>'`）——本轮就有过一次：矩阵跑的是没有该修复的旧二进制，
  结论被白白浪费了一轮。
- RVVM 固定在 `src/lib.rs`、`csrc/rvvm_shim.c`、`scripts/build-rvvm.sh`，升级时同步哈希和供应链文档。
  `build-rvvm.sh` 解包后会给 `src/util/utils.h` 的 UTF-8 解码打两处掩码补丁（`0x1F`→`0x3F`，否则中文目录下串口日志/磁盘打不开）——
  别删，上游修好后才能删；改它要让 `build-rvvm.sh` 的 revision 标记跟着变以强制重解包。
- 上游 RVVM 当前静态库目标的对象依赖不完整，`build-rvvm.sh` 同时生成动态目标的对象清单并检查 `elf_load` 已归档。不要退回会漏掉 `bin_objcopy` 的静态-only 命令。
- 项目业务无 crates.io 或 C 密码库依赖。新增依赖前先确认标准库／RVVM 能否完成。
- `unsafe` 留在 `engine` 和 `platform`，并写 SAFETY 注释。
- 来宾是 musl：chroot/sysroot 里的可执行文件不能从来宾侧直接 exec，也不能用它们的绝对路径判断"是否存在"（那些路径是 chroot 内部的符号链接）。一律通过 `guest/chroot-tool` 包装——它还必须在 chroot 内按路径重新进入工作目录，否则相对参数全部失败。同理，rustup 的 shim 在构建机上也是悬空的（指向来宾里的 `/usr/bin/rustup-init`），判断用 `lexists`。
- 下载一律按校验和取信，镜像地址只是参数：`AGENT_LINUX_MIRROR`、`AGENT_ALPINE_X86_MIRROR`、`AGENT_DEBIAN_MIRROR`、`AGENT_RUST_DIST`。构建期能用的国内镜像：TUNA 的 kernel/alpine/debian、rsproxy.cn 的 rust dist。
- `release.yml` 只能手动触发；推送 main 不自动发布未经真实 Win7 验证的版本。
