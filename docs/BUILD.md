# 构建指南

## 1. 核心与代理

安装 `nightly-2026-11-28` 的 rustfmt、clippy；测试代理还需要 Python 3：

```sh
sh scripts/check-core.sh
cargo test --no-default-features -- --test-threads=1
python3 tests/test_guest.py -v
```

业务代码没有 crates.io 依赖，也不链接 libssh2。

## 2. Linux 完整开发构建

```sh
scripts/build-rvvm.sh linux
scripts/build-linux.sh /absolute/path/to/fw_payload.bin
```

RVVM 源和固件哈希见 `docs/SUPPLY_CHAIN.md`。构建脚本同时生成静态与动态库目标以得到完整对象集合，并检查 `elf_load` 已进入静态归档。

## 3. Windows 7 SP1 x64

安装固定 LLVM-MinGW MSVCRT 和带 rust-src 的 nightly：

```sh
export LLVM_MINGW=/opt/llvm-mingw-20261117-msvcrt
scripts/build-rvvm.sh windows
scripts/build-win7.sh /absolute/path/to/fw_payload.bin
```

脚本使用 `x86_64-win7-windows-gnu`、`-Z build-std=std,panic_abort` 和静态 RVVM，输出 `dist/agent-vm.exe`、导入报告和 SHA-256。不再需要 libssh2、mbedTLS 或它们的环境变量。

## 4. Alpine 模板

部署机完全断网，因此模板必须自带全部开发工具：`image/agent-dev-packages.txt` 是预置清单（228 条，解析后安装 1273 个包 / 4.47 GiB），覆盖 GCC/G++/Fortran、Clang/LLVM/lld/mold、Rust（含 rustfmt/clippy/rust-analyzer）、Go（含 gopls/delve）、Python（含 pip/uv/pipx/ruff/numpy）、Node/npm/typescript/pnpm、Ruby、PHP、Java 21 + Maven + Gradle、Lua/Tcl/Perl/Pike，常用库 `-dev`，以及 PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2（安装但不 `enable`，开机不启动）。实测：解析为 1273 包 / 4578 MiB，provisioning 后 rootfs 占用 4.7 GiB、86,136 文件；默认模板与默认工作盘因此提高到 16 GiB（raw 稀疏文件，实际只按写入量占盘，实测模板占 6.4 GiB）。

生态兼容层同样一次性预置，且不新增常驻进程：`gcompat` 运行预编译 glibc 二进制；`podman`/`buildah`/`skopeo`/`crun`/`passt` 可 `podman load` 离线镜像 tar；`debootstrap`+`dpkg` 在来宾里构建 Debian chroot（glibc/apt 生态）；`qemu` 提供跨架构模拟。rootless 容器所需的 `subuid`/`subgid` 区间由 provision 写入 `agent` 账户。

在可联网的 riscv64 构建来宾中准备该清单与 `guest/` 文件，然后运行 `image/provision-agent-dev.sh`。`AGENT_APK_REPOSITORY` 应指向受控 Alpine 快照；安装完成后 `/etc/agent-packages.txt` 记录实际完整版本。`AGENT_APK_OFFLINE_CACHE=1` 额外把已安装包与本地索引存入 `/opt/agent-apk-cache`，运行期可离线 `apk fix`／重装被误删的文件（这是修复覆盖，不是离线安装新包）。改清单后先跑 `python3 image/check-packages.py`，它会按官方 riscv64 索引解析每一个包名。
脚本按 rootfs 的 `/etc/apk/arch` 校验目标架构，所以既可以在真实 riscv64 来宾里运行，也可以在 qemu-user chroot 里运行。

将 provisioned rootfs 取出后：

```sh
AGENT_VM_DISK_SIZE_GIB=32 image/build-template.sh \
  ROOTFS KERNEL_IMAGE agent-template.img agent.pub root.pub root.hash agent.hash
```

Windows 交叉编译用的是另一个 chroot：先在联网的构建机上运行
`image/build-mingw-chroot.sh <rootfs>/opt/debian-mingw`（Debian trixie riscv64 minbase + mingw-w64），
`build-template.sh` 会把 CMake 工具链文件与 `win7-check` 一并装进模板。规则与第三方库取舍见 `docs/WIN7-COMPAT.md`。

公钥和密码哈希参数均可选。提供哈希可启用相应账户的密码认证；提供公钥可启用密钥认证。默认模板大小为 16 GiB。模板生成器使用 GPT，安装 OpenSSH、SFTP、控制代理和原生扩容工具，删除历史主机密钥，由每个克隆首次启动生成新主机密钥。工作盘只保存操作系统，不保存 CPU／内存等隐藏硬件元数据。

OpenSSH 自带 SFTP subsystem，不安装 agent 文件传输服务。

## 5. 验证边界

Linux 构建、代理集成、最终 PE 链接、Wine 和真实 Win7 是不同结论。真实 Win7 SP1 未执行时，只能报告开发版或预发布，不得声称稳定支持。
