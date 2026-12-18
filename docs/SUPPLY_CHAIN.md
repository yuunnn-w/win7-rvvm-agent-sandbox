# 供应链与第三方组件

## 固定输入

| 输入 | 提交／版本 | SHA-256 |
|---|---|---|
| RVVM 源码 tar.gz | `0056633b9a759ec833bf4f957258f202ed5daf1f` | `5e6fe3ecea9402d8c53ff3d56e78053269075f9f0ca85409bbb040d007187bee` |
| LLVM-MinGW MSVCRT | 20261215 | `3977993456c53a4347f444c103d84db2dc05a83e358c3a30816601ed1ad6a9a7` |
| Alpine minirootfs | 3.25.1 riscv64 | `a063c755016f21902d3fee36674737e9dffd2008b610eeefe59221512c93cd72` |
| Linux 源码 tar.xz | 6.18.68 | `9d7f704852de64d324b3583de3c639762895dfb4a00ef788a7109ac6591e340b` |
| 原型 fw_payload.bin | 上游 2026.01 推荐文件 | `8699fda87c2f7dd56f8e1261219b4889c5ee699906a76f5c82414685c6471d02` |

RVVM 有一个**本地一行补丁**（`scripts/build-rvvm.sh` 在解包后幂等应用）：上游 `src/util/utils.h` 的
`utf8_decode_code_point` 把 3 字节序列的第二字节、4 字节序列的第三字节掩码写成 `0x1F`（应为 `0x3F`），
含 `交`（U+4EA4 = `E4 BA A4`）这类续字节带 `0x20` 位的字符的路径会被解成不存在的码点，`rvopen()` 报
`ERROR_PATH_NOT_FOUND (3)`——宿主在中文目录（如 `交付包\`）下连自己的串口日志和磁盘都打不开。
补丁只改这两处掩码，tarball 本身仍按上表 SHA 校验；上游修复后删掉即可。

Rust 标准库构建依赖来自固定 rust-src。模板使用受控 Alpine 仓库快照和 `image/agent-dev-packages.txt` 包名清单，实际安装版本写入镜像 `/etc/agent-packages.txt`；需要审计时将该清单导出并随模板归档。
包名有效性由 `image/check-packages.py` 校验：它下载 Alpine `v3.25` riscv64 的 main+community 索引，逐个解析清单（Alpine 的 clang/LLVM/PHP/Java 包名带版本号，写错要拖到在 riscv64 构建来宾里 `apk add` 才暴露）。
部署机没有网络，所以清单必须自足：只在构建期取包，运行期不做任何网络安装或更新。`AGENT_APK_OFFLINE_CACHE=1` 时额外把已安装包的 `.apk` 与本地索引存入 `/opt/agent-apk-cache`，提供离线 `apk fix`／误删修复能力（修复覆盖，不是离线安装新包）。

## 模板里预置的额外输入（构建期下载，运行期不联网）

| 内容 | 来源 | 记录位置 |
|---|---|---|
| Windows 交叉链 | Debian trixie riscv64 minbase + `gcc/g++-mingw-w64-x86-64`、`mingw-w64-tools`（Alpine 的 riscv64 仓库没有 mingw-w64） | 镜像 `/etc/agent-chroot-packages.txt` |
| x86_64 Linux sysroot（musl） | Alpine v3.25 x86_64 的 `musl-dev`、`musl`、`linux-headers`、`libstdc++-dev` | `/opt/sysroot-x86_64-linux-musl/.agent-sysroot-flavour` |
| x86_64 Linux sysroot（glibc） | Debian trixie amd64 的 `libc6-dev-amd64-cross`、`libgcc/libstdc++-14-dev-amd64-cross`、`linux-libc-dev-amd64-cross`、`libc6-amd64-cross` | 同上 `…-gnu` |
| Rust 工具链 | rustup：stable 与钉住的 `nightly-2026-12-18`（含 `rust-src`）+ Windows/x86_64-Linux 目标 std | 镜像 `/etc/agent-rust-toolchains.txt` |

下载主机是偏好而不是正确性输入：内核按 `SHA` 校验，Alpine/Debian 包按各自索引解析后
校验包内哈希。可用 `AGENT_LINUX_MIRROR`、`AGENT_ALPINE_X86_MIRROR`、`AGENT_DEBIAN_MIRROR`、
`RUSTUP_DIST_SERVER`／`RUSTUP_UPDATE_ROOT` 指向国内镜像（kernel.org/alpine/debian 用
`mirrors.tuna.tsinghua.edu.cn`，Rust 用 `rsproxy.cn`）；这些变量的取值与实测结果记录在
`docs/VERIFICATION.md`。

## 升级这些输入（只能发生在构建期）

部署机断网，"更新版本"在这里等于"重新构建模板"，没有运行期升级这条路。每一项都有对应的
记录位置，改完必须让门禁重新解析一遍，而不是等到模板构建或来宾启动时才发现：

| 要升级的东西 | 改哪里 | 同时必须做的检查 |
|---|---|---|
| 内核点版本 | `scripts/build-kernel.sh` 的 `VERSION` 与 `SHA` | 只在同一 LTS 线内直接换点版本（理由见 `docs/adr/0001`）；生成 `.config` 后确认 `POWER_RESET_SYSCON_POWEROFF`、`EXT4_FS`、`BLK_DEV_NVME`、`R8169` 仍是 `y`——这四项坏掉分别表现为关机无响应、根盘不挂载、没有盘、没有网；再确认 `TUN`、`BRIDGE`、`VETH`、`WIREGUARD`、`NF_TABLES`、`NF_CONNTRACK`、`IP_NF_IPTABLES`、`NETFILTER_XT_TARGET_MASQUERADE`、`NETFILTER_XT_NAT` 也是 `y`。两条纪律：①镜像里没有 `/lib/modules`，写成 `m` 等于不存在（来宾侧表现是 `ip tuntap add` 报 `open: No such file or directory`）；②`scripts/config --set-val` 对**这个版本里不存在的符号**是静默无操作的，所以只能对着生成出来的 `.config` 检查，不能对着脚本里的参数列表检查（`IP_NF_TARGET_MASQUERADE` 在 6.18 已经改名，曾经就是这样静默失效的） |
| Alpine 版本 | rootfs 下载处的版本号与 `SHA` | `python3 image/check-packages.py` 换索引重跑；`clangNN`/`phpNN`/`rust-clippy` 这类带版本的包名每个版本都可能变（3.24 上 `clang` 与 `phpNN-cli` 都不存在；3.25 起是 `clang23`/`php85`/`openjdk25-jdk`/`lua5.5`） |
| 预置包 | `image/agent-dev-packages.txt` | 同上；新包只能安装、不能 enable（AGENTS 原则 17，运行开销不允许变差） |
| Rust | `image/preseed-rustup.py` 的 `AGENT_RUST_STABLE`／`AGENT_RUST_NIGHTLY` | `nightly-…` 必须与 `rust-toolchain.toml`、`scripts/build-win7.sh` 的钉住一致——tier-3 的 `x86_64-win7-windows-gnu` 要用同一晚的 `rust-src`；目标 std 只给 stable 通道装 |
| 交叉工具链（chroot / sysroot） | `image/build-mingw-chroot.sh`、`image/build-x86-linux-sysroot.sh` 的 Debian/Alpine 版本与包名 | 重新生成后 `/etc/agent-chroot-packages.txt` 与 sysroot 的 `.agent-sysroot-flavour` 会刷新；`guest/win7-check` 的禁用清单要和 `scripts/build-win7.sh` 保持一致 |
| 其他语言（Go/Python/Node/Java/Ruby/PHP/Rust 发行版包） | 跟随 Alpine 仓库，要更新基本等于换发行版小版本 | 目前只有 Rust 实现了"绕开发行版预置"（`preseed-rustup.py`）。给别的语言做同样的事要满足同样三步：构建期下载并按校验和取信、把结果写进镜像里的 `/etc/agent-*.txt` 记录、不新增常驻进程 |

Alpine 在 point release 之间不更新工具链（3.25.x 期间 gcc/clang 版本固定），所以"想要更新的
语言版本"通常意味着升到下一个 minor：代价是整份清单重新解析、`image/agent-dev-packages.txt`
里的版本化包名逐个核对，以及重新跑一遍真实启动验收。

## 可复现性（实测，不是断言）

同一份 rootfs、同一个内核 Image、同一个 HEAD 连做两次模板：

- **已经确定的部分**：GPT 完全一致。证据是钉住分区 UUID 前后两次对照：之前第一处差异在第
  528 字节（GPT 头的 CRC），之后第一处差异移到第 1049649 字节——前 1 MiB（含两份分区表）
  已经没有差别。磁盘 label id、文件系统 UUID、ext4 `hash_seed`、所有文件的 mtime
  （`SOURCE_DATE_EPOCH`/`E2FSPROGS_FAKE_TIME`）也都一致。
- **仍然不一致的部分**：第一处差异在文件内偏移 1049649，即分区起始（1 MiB）+ 1073 ——
  ext4 超级块的时间字段（`s_wtime`/`s_last_check` 区域）。`mkfs.ext4` 不接受把这些时间钉住的
  参数，`tune2fs -T` 只改"上次检查时间"，所以**整张模板不是字节级可复现的**。
- 结论：模板的**内容**可复现（同一 rootfs 得到同样的文件、同样的 UUID、同样的分区表），
  整图 sha 会随构建时刻变化。要核对一份模板，用它的输入清单（`/etc/agent-packages.txt`、
  `/etc/agent-chroot-packages.txt`、`/etc/agent-rust-toolchains.txt`）加逻辑容量，
  而不是原始字节。
- 作为对照：宿主程序 `agent-vm.exe` 在同一份源码上两次构建**字节完全相同**
  （`c075f625…`，且跨两个提交都一致）——那才是发布产物按 sha 校验的依据。跨机器
  （CI 与本地）不承诺字节一致：工具链与链接器环境不同。

## 来宾日志里的 "RVVM v0.2.0-gxxxxxxx" 不是上游版本

真实启动的串口横幅是 `Platform Name : RVVM v0.2.0-g0697cc3`、`Machine model: RVVM v0.2.0-…`。
这个字符串是 RVVM 构建时用 `git describe` 得到的**版本描述**，在离线 tar.gz 上没有上游 tag 时退化成本仓库
的最近 tag + 短哈希——`g0697cc3` 是**本仓库当时的 HEAD**，不是 RVVM 的提交。它不影响行为。

要核对真正的 RVVM 版本，看宿主侧 `agent-vm --version` 的第二行 `rvvm=<commit>`，它与本文件"固定输入"表里
钉住的提交一致；`docs/SUPPLY_CHAIN.md` 的哈希才是权威。是否改钉到上游 release tag：不改——上游没有可用的
riscv64 静态库发布，且我们的 shim 依赖其源码内布局（见 `scripts/build-rvvm.sh` 的对象清单检查）。


## 已移除组件

0.2.0 不再构建或链接 libssh2、mbedTLS，不再有 RVVM fail-closed TAP 补丁。SSH 服务由来宾 Alpine OpenSSH 包提供，宿主管理面不链接密码库。

## 发布义务

项目自有代码为 GPL-3.0-only；RVVM 库为 MPL-2.0。LLVM-MinGW、Rust、Linux、OpenSBI、U-Boot、Alpine/OpenSSH 保留各自许可证。分发 exe、固件或模板时附带 `LICENSE`、`THIRD_PARTY_NOTICES.md`、构建脚本及满足适用许可证要求的对应源码获取方式。

仓库不包含用户私钥、密码哈希、工作盘或真实主机密钥。原型固件用于复现验证；正式发布应从固定 OpenSBI/U-Boot 源码重建并归档对应源码。
