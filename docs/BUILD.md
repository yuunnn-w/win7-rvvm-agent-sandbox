# 构建指南

## 1. 核心与代理

安装 `nightly-2026-12-18` 的 rustfmt、clippy；测试代理还需要 Python 3：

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
export LLVM_MINGW=/opt/llvm-mingw-20261215-msvcrt
scripts/build-rvvm.sh windows
scripts/build-win7.sh /absolute/path/to/fw_payload.bin
```

脚本使用 `x86_64-win7-windows-gnu`、`-Z build-std=std,panic_abort` 和静态 RVVM，输出 `dist/agent-vm.exe`、导入报告和 SHA-256。不再需要 libssh2、mbedTLS 或它们的环境变量。

## 4. Alpine 模板

部署机完全断网，因此模板必须自带全部开发工具：`image/agent-dev-packages.txt` 是预置清单（**458 条**，解析后的包数与实际占用见 `docs/VERIFICATION.md`），覆盖 GCC/G++/Fortran、Clang/LLVM/lld/mold、调试与性能分析（gdb、lldb、valgrind、bpftrace、strace、perf）、静态分析与文档（cppcheck、bear、doxygen、include-what-you-use、gcovr、lcov）、Rust（rustfmt/clippy/rust-analyzer/rustup + cargo-audit/deny/edit/nextest、just、hyperfine、mdbook、taplo、watchexec、cbindgen）、Go（gopls/delve + golangci-lint/staticcheck/go-task/gotestsum/gojq）、Python（pip/uv/pipx/ruff + scipy/matplotlib/sklearn/statsmodels/sympy/dask/opencv/pyarrow + django/fastapi/sqlalchemy/celery + mypy/black/isort/tox/pytest 插件 + sphinx/mkdocs/poetry）、Node（npm/pnpm/yarn/esbuild + 见下）、Ruby（bundler/rspec/nokogiri/pg/sqlite3）、PHP 8.5 与它的常用扩展、phpunit、Lua（luarocks + 常用模块）、Perl（DBI/JSON/LWP/Mojolicious）、Tcl/Pike、Java 21 + Maven + Gradle、R + gnuplot，常用库 `-dev`，跨语言工具（`gh`、pre-commit、shfmt、yamllint、lazygit、glab、git-lfs/svn/hg），以及 PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2（安装但不 `enable`，开机不启动）。

Node 的前端栈分两层，都不走 apk（Alpine 不打包它们）：`image/agent-npm-packages.txt` 的 9 个 CLI 装到全局前缀 `/usr/local`（含 TypeScript 7.0.2——apk 的 `typescript` 是 5.9.2，已从清单移除），`image/agent-npm-offline.txt` 的 71 个前端/后端库只灌进 npm 的离线缓存，运行期用 `npm install --offline <name>@<version>` 在项目里装出来。用法与边界见 `docs/OPERATIONS.md` §4.4。

实测（0.5.0 这一轮）：解析为 **2117 包 / 7071.6 MiB**；**24 GiB** 模板上 `inspect` 报
`guest_fs_used_bytes = 14,821,199,872`（13.80 GiB）、`guest_minimum_120_percent_bytes = 17,785,439,847`，
`allocated_bytes` 13.66 GiB（raw 稀疏文件，实际只按写入量占盘）。同一份模板 clone 出来的工作盘在真实 Win7 机器上
首启之后来宾里 `df` 报 `used 16G / avail 8.2G`——多了首启创建的 2 GiB swapfile，那是 `guest/agent-firstboot` 在
**工作盘**上做的，不在模板里。两个口径的差（`inspect` 读 ext4 超级块的块数、`df` 要扣预留块）不影响结论：
默认模板与工作盘必须是 24 GiB，16 GiB 放不下（`docs/adr/0006`），而且容量门禁是按已用空间的 120% 把关的。

生态兼容层同样一次性预置，且不新增常驻进程：`gcompat` 运行预编译 glibc 二进制；`podman`/`buildah`/`skopeo`/`crun`/`passt` 可 `podman load` 离线镜像 tar；`debootstrap`+`dpkg` 在来宾里构建 Debian chroot（glibc/apt 生态）；`qemu` 提供跨架构模拟。rootless 容器所需的 `subuid`/`subgid` 区间由 provision 写入 `agent` 账户。

在可联网的 riscv64 构建来宾中准备该清单与 `guest/` 文件，然后运行 `image/provision-agent-dev.sh`。`AGENT_APK_REPOSITORY` 应指向受控 Alpine 快照；安装完成后 `/etc/agent-packages.txt` 记录实际完整版本。`AGENT_APK_OFFLINE_CACHE=1` 额外把已安装包与本地索引存入 `/opt/agent-apk-cache`，运行期可离线 `apk fix`／重装被误删的文件（这是修复覆盖，不是离线安装新包）。改清单后先跑 `python3 image/check-packages.py`，它会按官方 riscv64 索引解析每一个包名。
脚本按 rootfs 的 `/etc/apk/arch` 校验目标架构，所以既可以在真实 riscv64 来宾里运行，也可以在 qemu-user chroot 里运行。

将 provisioned rootfs 取出后：

```sh
AGENT_VM_DISK_SIZE_GIB=32 image/build-template.sh \
  ROOTFS KERNEL_IMAGE agent-template.img agent.pub root.pub root.hash agent.hash
```

交叉工具链在构建期一次性生成，全部随模板进入断网机器：

```sh
# Windows：Debian trixie riscv64 chroot + mingw-w64（Alpine 的 riscv64 仓库没有它）
image/build-mingw-chroot.sh "$ROOTFS/opt/debian-mingw" \
  https://mirrors.tuna.tsinghua.edu.cn/debian/
# x86_64 Linux：glibc cross sysroot 给 C/C++（默认 -static），musl sysroot 只给 Rust 当链接驱动
AGENT_DEBIAN_MIRROR=https://mirrors.tuna.tsinghua.edu.cn/debian/ \
  image/build-x86-linux-sysroot.sh "$ROOTFS"
# Rust：预置 stable 与钉住的 nightly（含 rust-src）+ Windows/x86_64-Linux 目标 std
#   在构建机上下载与解包（模拟环境里解几百 MB 只有约 25 MiB/min），
#   chroot 里只跑不需要网络的 rustup 记账步骤
python3 image/preseed-rustup.py "$ROOTFS"        # AGENT_RUST_DIST 可指向 https://rsproxy.cn
```

`build-template.sh` 把 CMake 工具链文件、`win7-check` 审计脚本、`agent-cross`、
`agent-chroot-prepare` 和 `chroot-tool` 包装命令装进模板，并为 chroot 在 `/etc/fstab`
里写三条 bind 挂载。分层的理由与明确不做的部分（32 位、嵌入式）见
`docs/adr/0005-cross-compile-topology.md`；Windows 的规则见 `docs/WIN7-COMPAT.md`。

下载主机只是偏好，不是正确性输入：`scripts/build-kernel.sh` 的 `AGENT_LINUX_MIRROR`、
`image/build-x86-linux-sysroot.sh` 的 `AGENT_ALPINE_X86_MIRROR`／`AGENT_DEBIAN_MIRROR`
都可以指向国内镜像，归档一律按 SHA-256 或包索引校验。

公钥和密码哈希参数均可选。提供哈希可启用相应账户的密码认证；提供公钥可启用密钥认证。默认模板大小为 24 GiB（见 `docs/adr/0006`）。模板生成器使用 GPT，安装 OpenSSH、SFTP、控制代理和原生扩容工具，删除历史主机密钥，由每个克隆首次启动生成新主机密钥。工作盘只保存操作系统，不保存 CPU／内存等隐藏硬件元数据。

OpenSSH 自带 SFTP subsystem，不安装 agent 文件传输服务。

## 5. 验证边界

Linux 构建、代理集成、最终 PE 链接、Wine 和真实 Win7 是不同结论。真实 Win7 SP1 未执行时，只能报告开发版或预发布，不得声称稳定支持。
