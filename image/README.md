# 镜像构建

来宾镜像面向**完全断网**的部署机：开发工具链和依赖在构建期一次装全，运行期不做任何网络安装或更新。

1. 校验清单可解析（改 `agent-dev-packages.txt` 后必做，Alpine 的 clang/LLVM/PHP/Java 包名带版本号）：

   ```sh
   python3 image/check-packages.py
   ```

2. 用 `scripts/build-kernel.sh` 得到内核 `Image`。
3. 在可联网的 riscv64 构建来宾中运行 `provision-agent-dev.sh`，它会按 `agent-dev-packages.txt` 从 `AGENT_APK_REPOSITORY` 指向的受控快照安装，并把实际完整版本写入 `/etc/agent-packages.txt`。
4. （做 Windows 交叉编译时）在联网构建机上运行 `image/build-mingw-chroot.sh "$ROOTFS/opt/debian-mingw"`，
   它会 debootstrap 一个 riscv64 Debian chroot 并装上 mingw-w64 交叉链（默认只有 x86-64；
   `MINGW_I686=1` 才加 32 位。`YY_THUNKS=objs|objs+lib|none` 控制是否内置 YY-Thunks，默认 none，
   理由见 `docs/WIN7-COMPAT.md`）。
5. （做 x86_64 Linux 交叉编译时）运行 `image/build-x86-linux-sysroot.sh "$ROOTFS"`：
   解出 Debian 的 amd64-cross glibc sysroot（C/C++ 用，包装命令默认 `-fuse-ld=lld -static`）
   与 Alpine x86_64 的 musl sysroot（只给 Rust 的 musl 目标当链接驱动），并安装
   `x86_64-linux-{gnu,musl}-gcc/g++/cc/c++` 包装命令与两份 CMake 工具链文件。来宾自带的
   clang22/lld22 有 X86 后端，两个发行版的 riscv64 仓库都没有 x86-64 的交叉 gcc。
6. （要 Rust 的新版本或 Windows/x86_64-Linux 目标时）在**构建机**上运行
   `python3 image/preseed-rustup.py "$ROOTFS"`：下载并解包 stable 与钉住的 nightly
   （含 `rust-src`）、Windows 与 x86_64-Linux 目标 std 到 rootfs 的 `/opt/rustup`，
   写 `/opt/cargo/config.toml`（交叉链接器），并在 `/usr/local/bin` 放 rustup 包装命令；
   chroot 里只执行不需要网络的 `rustup-init`／`rustup default` 记账步骤。
   为什么在构建机上做：在 qemu 模拟里解这些包实测只有约 25 MiB/min。
   实际预置内容记录在镜像的 `/etc/agent-rust-toolchains.txt`。`AGENT_RUST_DIST` 可指向
   国内镜像（`https://rsproxy.cn`），每个包都按 channel 文件里的 `xz_hash` 校验。
7. 正常关机并取出 rootfs，在构建机运行 `build-template.sh`。它安装 OpenSSH、原生 SFTP、控制代理与磁盘扩容服务，配置可选公钥／密码哈希，把 chroot 的包装命令（`chroot-tool`、`agent-cross`、`agent-chroot-prepare`）与 `win7-check` 装进模板，为 chroot 写 bind 挂载，在内核命令行加 `rootflags=discard`，删除历史主机密钥，生成 raw sparse 模板。

```sh
AGENT_VM_DISK_SIZE_GIB=32 image/build-template.sh \
  ROOTFS KERNEL_IMAGE agent-template.img agent.pub root.pub root.hash agent.hash
```

除前三项外，认证参数均可省略。磁盘大小默认 16 GiB（raw 稀疏文件，只按实际写入占用磁盘），必须为正整数。

## 预置规模

清单 244 条（`image/check-packages.py` 逐条解析 Alpine v3.24 riscv64 的 main+community 索引，包名写错在门禁就失败）。
实测规模（同一构建流水线的当前值，逐项见 `docs/VERIFICATION.md`）：`apk add` 把清单解析为 **1325 个包 / 5103.7 MiB**；
provisioning 在 qemu-user chroot 中执行，含 `AGENT_APK_OFFLINE_CACHE=1` 的本地仓库后 rootfs 为 **11 GB、111,798 个文件**
（其中 `/opt/agent-apk-cache` 1.9 GB）。交叉工具链在此之上再加：Debian mingw chroot 1.2 GB、x86_64 glibc sysroot 68 MB、
x86_64 musl sysroot 48 MB、预置 Rust（stable + 钉住的 nightly，含 `rust-src` 与目标 std）2.0 GB。
最终 16 GiB 模板文件实际占用 **11 GB**（raw 稀疏文件，只按写入量占盘）。清单覆盖 C/C++/Fortran、Rust、Go、Python、Node、Ruby、PHP、Java 21 + Maven + Gradle、Lua/Tcl/Perl/Pike，常用库 `-dev`，以及 PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2——服务只安装不 `enable`，开机不启动，不增加常驻进程。

生态兼容层同样预置：`gcompat`（glibc 预编译二进制）、`podman` 全家桶（可离线 `podman load`）、`debootstrap`+`dpkg`（来宾内构建 Debian chroot）、`qemu`（跨架构模拟）。rootless 容器所需的 `subuid`/`subgid` 由 provision 写入 `agent` 账户。

想要离线修复能力时用 `AGENT_APK_OFFLINE_CACHE=1`：`provision-agent-dev.sh` 会把已安装包的 `.apk` 与索引存入 `/opt/agent-apk-cache`，`build-template.sh` 保留该本地仓库，运行期可 `apk fix`。代价约等于这些包的压缩下载体积；它不提供离线安装新包的能力。

模板不应包含用户私钥、通用公开密码或工作日志。SSH/SFTP 使用 Linux 原生账户和权限；没有 `/workspace` 或自定义文件协议限制。`build-template.sh` 接受任何已写入 `/etc/agent-packages.txt` 的 rootfs，不强制依赖 `/etc/alpine-release`。
