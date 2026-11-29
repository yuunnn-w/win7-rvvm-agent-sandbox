# 构建指南

## 1. 核心检查

安装 `nightly-2026-11-28` 的 `rust-src`、`rustfmt` 和 `clippy`：

```sh
rustup toolchain install nightly-2026-11-28 --profile minimal --component rust-src,rustfmt,clippy
cargo test --no-default-features
sh scripts/check-core.sh
```

核心没有业务 crates.io 依赖。完整 Win7 构建的 `-Z build-std` 会使用 Rust 源码自身的依赖；首次准备这些依赖需要受控构建机网络，正式离线构建应冻结 Cargo 缓存并使用 `CARGO_NET_OFFLINE=true`。

## 2. 固定工具链

| 组件 | 固定版本 |
|---|---|
| Rust | `nightly-2026-11-28`，`rustc 1.102.0-nightly (c82ce1563)` |
| RVVM | `abb3ace2cd5a8ed7be00394212551abd630745e1`＋项目网络补丁 |
| LLVM-MinGW | 20261117，MSVCRT，Clang 23.1.6 |
| libssh2 | `dd1546700d0ed8ff7138bc1ccc288286fb3ab2b4`（1.11.2_DEV） |
| mbedTLS | 3.6.8 官方发布包 |
| Alpine | 3.24.4 riscv64，包版本见 `image/alpine-3.24.4-packages.lock` |
| Linux | 6.18.62，最小配置片段见 `image/linux-6.18.62.fragment` |

LLVM-MinGW 官方资产：

```text
llvm-mingw-20261117-msvcrt-ubuntu-22.04-x86_64.tar.xz
SHA-256 4966284839f53d1f11dfbb73f0c30f8a390e6114355b727d858043c1232b649c
```

下载、校验并解压后：

```sh
export LLVM_MINGW=/opt/llvm-mingw-20261117-msvcrt
```

## 3. 完整 Linux 开发构建

需要 C 编译器、make、pkg-config、libssh2 开发库。此形态用于开发和 Linux 对照，不是 Win7 发布物：

```sh
sh scripts/build-rvvm.sh linux
sh scripts/build-linux.sh /secure/fw_payload.bin
```

## 4. Windows 7 SP1 x64 完整构建

```sh
export LLVM_MINGW=/opt/llvm-mingw-20261117-msvcrt
sh scripts/build-rvvm.sh windows
sh scripts/build-libssh2-win.sh
sh scripts/build-win7.sh /secure/fw_payload.bin
```

脚本完成以下门禁：

- 固件 SHA-256 默认固定为 `8699fda87c2f7dd56f8e1261219b4889c5ee699906a76f5c82414685c6471d02`；
- 自建 Win7 Tier 3 `std,panic_abort`，不使用普通 `x86_64-pc-windows-gnu` 替代；
- RVVM 与 Rust 不跨编译器做隐式 LTO；
- 用真实 compiler-rt/libunwind 归档提供 `libgcc`/`libgcc_eh` 名称，不使用空归档；
- 静态链接 RVVM、libssh2、mbedcrypto、everest 和 p256m；
- 扫描 PE 导入、已知越界 API、体积和 SHA-256。

输出为 `dist/agent-vm.exe`、`dist/agent-vm.imports.txt` 和 `dist/agent-vm.sha256`。

## 5. SSH 密钥格式

Win7 基线使用 RSA-SHA2，私钥使用 **PEM**：

```sh
ssh-keygen -t rsa -b 3072 -m PEM -f agent-id.pem
```

将 `agent-id.pem.pub` 的公钥内容用于模板构建，私钥仅由所有者保存并设为仅限本人读取。root 所有者使用另一对密钥。首次连接仍需通过串口核对主机指纹并显式 `--trust-on-first-use`。

## 6. 内核与模板

`image/linux-6.18.62.fragment` 在 riscv64 defconfig 上内建 NVMe、ext4、RTL8169、8250、cgroup、loop、FUSE 和 overlayfs，并关闭 RVV。相比全量生成配置，它更便于升级审查。运行：

```sh
sh scripts/build-kernel.sh
```

脚本固定源码哈希，应用片段，执行 `olddefconfig`，生成完整 `.config`、副本和 `Image`。实际启动验收所用完整配置仍可由该片段与钉版内核复现。

在一次性构建来宾中运行 `image/provision-agent-dev.sh`，它会安装锁定版本并配置服务。将 provisioned rootfs 取出后：

```sh
sh image/build-template.sh ROOTFS KERNEL_IMAGE agent-template.img \
  agent.pub root-owner.pub root.hash agent.hash
```

两个 `.hash` 文件分别含所有者的 crypt 密码哈希，不含明文。默认串口是本地所有者 root 控制台；哈希用于需要自行切换为 getty 登录的定制。模板生成器固定 MBR/ext4 UUID、统一时间戳、移除全部主机密钥、启用 `discard` 并计算 SHA-256。

## 7. Wine 验收

```sh
export WINEPREFIX=/secure/wine-agent-win7 WINEARCH=win64 WINEDEBUG=-all
winecfg -v win7
wine dist/agent-vm.exe --version
```

Wine 仅用于 Windows 实现路径回归，不证明真实 Win7 内核、加载器、安全软件或驱动行为。发布前必须执行 `docs/VERIFICATION.md` 中的真实 Win7 门禁。
