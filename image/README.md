# 镜像构建

来宾镜像面向**完全断网**的部署机：开发工具链和依赖在构建期一次装全，运行期不做任何网络安装或更新。

1. 校验清单可解析（改任何一份清单后必做，Alpine 的 clang/LLVM/PHP/Java 包名带版本号，
   npm 的每一项都钉死版本）：

   ```sh
   python3 image/check-packages.py
   ```

   它解析 `agent-dev-packages.txt`（Alpine riscv64 索引）与两份 npm 清单
   （`agent-npm-packages.txt` 全局 CLI、`agent-npm-offline.txt` 前端库缓存，按
   `name@version` 的 tarball URL 逐个确认存在）。

   这个名字门禁**证明不了一套组合可以一起装**。再加一道 `image/check-resolvable.sh`，它在配好仓库的
   riscv64 环境里（chroot 或构建来宾）跑 `apk add --no-cache --simulate`：

   ```sh
   cp image/agent-dev-packages.txt "$ROOTFS/tmp/"
   chroot "$ROOTFS" sh /tmp/check-resolvable.sh /tmp/agent-dev-packages.txt
   ```

   0.4.1 的两组互斥（`libc++` ↔ GNU `libunwind-dev`；`py3-brotlipy` ↔ `py3-brotli`）就是它 2 秒抓出来的，
   否则要等到 provisioning 才失败。

2. 用 `scripts/build-kernel.sh` 得到内核 `Image`。
3. 在可联网的 riscv64 构建来宾中运行 `provision-agent-dev.sh`，它会按 `agent-dev-packages.txt` 从 `AGENT_APK_REPOSITORY` 指向的受控快照安装，并把实际完整版本写入 `/etc/agent-packages.txt`。
   同一个脚本接着装 Node 的两层：按 `agent-npm-packages.txt` 用镜像自带的 npm 装全局 CLI（前缀 `/usr/local`），
   按 `agent-npm-offline.txt` 把前端库连同依赖灌进 npm 的离线缓存（装在 `/tmp` 的一次性项目里，装完即删，
   留下的是内容寻址缓存）。两份实际版本记到 `/etc/agent-npm-packages.txt` 与 `/etc/agent-npm-offline.txt`。
   清单是唯一真相：这一层每次都先撤销上一轮的全局包再装，重复执行结果一致。
   `AGENT_NPM_SKIP=1` 跳过整层，`AGENT_NPM_REGISTRY` 换镜像（换了就要两边一致，否则运行期 `--offline` 会 ENOTCACHED）。

   同一个脚本从 0.4.1 起还会给离线仓库的索引**签名**：没有签名时 apk 把本地索引当不可信来源，
   运行期 `apk fix --no-network <包>` 会打印 `[APK unavailable, skipped]`，删掉的文件回不来。
   所以构建时必须把 `image/keys/agent-vm-repo.rsa` 与 `.pub` 放进 `$ROOTFS/tmp/`
   （或用 `AGENT_APK_INDEX_KEY`/`AGENT_APK_INDEX_PUBKEY` 指到别处）。密钥对随仓库固定，签名是确定的
   （`SOURCE_DATE_EPOCH` + RSA PKCS#1 v1.5，实测同一索引签两次字节相同），不破坏可复现性；
   provisioning 还会清掉 `/etc/apk/keys` 里不属于任何包、也不是这把的残留密钥。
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

除前三项外，认证参数均可省略。磁盘大小默认 24 GiB（raw 稀疏文件，只按实际写入占用磁盘），必须为正整数。

## 预置规模

清单 **457 条**（`image/check-packages.py` 逐条解析 Alpine v3.24 riscv64 的 main+community 索引，包名写错在门禁就失败），
外加 **9 条 npm 全局 CLI** 与 **71 条 npm 前端/后端库**。
实测规模（0.4.1 那条流水线，逐项见 `docs/VERIFICATION.md`）：`apk add` 把清单解析为 **2114 个包 / 6401.5 MiB**；
provisioning 在 qemu-user chroot 中执行，含 `AGENT_APK_OFFLINE_CACHE=1` 的本地仓库与 npm 离线缓存后 rootfs 约 **13.5 GB**
（其中 `/opt/agent-apk-cache` 2.4 GB、`/root/.npm` 555 MB）。交叉工具链在此之上再加：Debian mingw chroot 1.2 GB、
x86_64 glibc sysroot 68 MB、x86_64 musl sysroot 48 MB、预置 Rust（stable + 钉住的 nightly，含 `rust-src` 与目标 std）2.0 GB。
最终 **24 GiB** 模板文件实际占用 **12.92 GiB** 文件系统已用（raw 稀疏文件，只按写入量占盘；16 GiB 已经装不下，见 `docs/adr/0006`）。
清单覆盖 C/C++/Fortran、Rust（含 cargo-audit/deny/edit/nextest、cbindgen、just、hyperfine、mdbook、taplo、watchexec）、
Go（含 gopls/delve/golangci-lint/staticcheck/go-task/gotestsum/gojq）、
Python（科学栈 scipy/matplotlib/sklearn/statsmodels/sympy/networkx/opencv/pillow/pyarrow/h5py/dask/nltk/shapely、
Web 与 DB 栈 django/fastapi/uvicorn/sqlalchemy/psycopg/redis/celery/httpx/pydantic/boto3、
开发工具 mypy/black/isort/flake8/pylint/pytest 插件/hypothesis/tox/ipython、文档 sphinx/mkdocs、打包 poetry/twine/flit）、
Node（npm/typescript 7/pnpm/yarn/esbuild + 全局 CLI 与可离线安装的前端库）、Ruby（bundler/rspec/nokogiri/pg/sqlite3）、
PHP 8.5 与常用扩展、phpunit、Lua（luarocks + 常用模块）、Perl（DBI/JSON/LWP/Mojolicious/YAML）、Tcl/Pike、
Java 21 + Maven + Gradle、R + gnuplot，常用库 `-dev`，以及 PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2
——服务只安装不 `enable`，开机不启动，不增加常驻进程。

生态兼容层同样预置：`gcompat`（glibc 预编译二进制）、`podman` 全家桶（可离线 `podman load`）、`debootstrap`+`dpkg`（来宾内构建 Debian chroot）、`qemu`（跨架构模拟）。rootless 容器所需的 `subuid`/`subgid` 由 provision 写入 `agent` 账户。

> 构建纪律：`provision-agent-dev.sh` 是**增量**的——`apk add` 不会卸载"从清单里删掉"的包
> （只有 Node 那一层每次都先撤销再按清单装）。要产出与清单完全一致的最小镜像，得从 minirootfs
> 重新建 rootfs；否则就在构建脚本里显式 `apk del`（本轮的 php84 层就是这么撤掉的）。

想要离线修复能力时用 `AGENT_APK_OFFLINE_CACHE=1`：`provision-agent-dev.sh` 会把已安装包的 `.apk` 与索引存入 `/opt/agent-apk-cache`，`build-template.sh` 保留该本地仓库，运行期可 `apk fix --no-network --allow-untrusted <包>`（本地索引没有签名，实测不带这个标志会打印 `(1/1) [APK unavailable, skipped]`，文件不会回来）。想让它默认工作，要在构建期给索引签名：生成密钥对、`abuild-sign`、把公钥放进 `/etc/apk/keys` —— 本轮没做，记在 CHANGELOG 的后续项。代价约等于这些包的压缩下载体积；它不提供离线安装新包的能力。

模板不应包含用户私钥、通用公开密码或工作日志。SSH/SFTP 使用 Linux 原生账户和权限；没有 `/workspace` 或自定义文件协议限制。`build-template.sh` 接受任何已写入 `/etc/agent-packages.txt` 的 rootfs，不强制依赖 `/etc/alpine-release`。
