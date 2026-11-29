# 镜像构建

来宾镜像面向**完全断网**的部署机：开发工具链和依赖在构建期一次装全，运行期不做任何网络安装或更新。

1. 校验清单可解析（改 `agent-dev-packages.txt` 后必做，Alpine 的 clang/LLVM/PHP/Java 包名带版本号）：

   ```sh
   python3 image/check-packages.py
   ```

2. 用 `scripts/build-kernel.sh` 得到内核 `Image`。
3. 在可联网的 riscv64 构建来宾中运行 `provision-agent-dev.sh`，它会按 `agent-dev-packages.txt` 从 `AGENT_APK_REPOSITORY` 指向的受控快照安装，并把实际完整版本写入 `/etc/agent-packages.txt`。
4. （可选，做 Windows 交叉编译时）在联网构建机上运行 `image/build-mingw-chroot.sh "$ROOTFS/opt/debian-mingw"`，
   它会 debootstrap 一个 riscv64 Debian chroot 并装上 mingw-w64 交叉链（`YY_THUNKS=objs|objs+lib|none` 控制是否内置 YY-Thunks，默认 objs）。
5. 正常关机并取出 rootfs，在构建机运行 `build-template.sh`。它安装 OpenSSH、原生 SFTP、控制代理与磁盘扩容服务，配置可选公钥／密码哈希，删除历史主机密钥，生成 raw sparse 模板。

```sh
AGENT_VM_DISK_SIZE_GIB=32 image/build-template.sh \
  ROOTFS KERNEL_IMAGE agent-template.img agent.pub root.pub root.hash agent.hash
```

除前三项外，认证参数均可省略。磁盘大小默认 16 GiB（raw 稀疏文件，只按实际写入占用磁盘），必须为正整数。

## 预置规模

清单 228 条。实测：`apk add --simulate` 解析为 1273 个包 / 4578 MiB（4.47 GiB），真实安装后 rootfs 占用 4.7 GiB、86,136 个文件；启用离线缓存时另有 1.7 GiB 的 `.apk` 与索引。因此在 qemu-user chroot 里 provisioning 约 958 秒。包含 C/C++/Fortran、Rust、Go、Python、Node、Ruby、PHP、Java 21 + Maven + Gradle、Lua/Tcl/Perl/Pike，常用库 `-dev`，以及 PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2——服务只安装不 `enable`，开机不启动，不增加常驻进程。

生态兼容层同样预置：`gcompat`（glibc 预编译二进制）、`podman` 全家桶（可离线 `podman load`）、`debootstrap`+`dpkg`（来宾内构建 Debian chroot）、`qemu`（跨架构模拟）。rootless 容器所需的 `subuid`/`subgid` 由 provision 写入 `agent` 账户。

想要离线修复能力时用 `AGENT_APK_OFFLINE_CACHE=1`：`provision-agent-dev.sh` 会把已安装包的 `.apk` 与索引存入 `/opt/agent-apk-cache`，`build-template.sh` 保留该本地仓库，运行期可 `apk fix`。代价约等于这些包的压缩下载体积；它不提供离线安装新包的能力。

模板不应包含用户私钥、通用公开密码或工作日志。SSH/SFTP 使用 Linux 原生账户和权限；没有 `/workspace` 或自定义文件协议限制。`build-template.sh` 接受任何已写入 `/etc/agent-packages.txt` 的 rootfs，不强制依赖 `/etc/alpine-release`。
