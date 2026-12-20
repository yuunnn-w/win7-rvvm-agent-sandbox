# win7-rvvm-agent-sandbox

在 Windows 7 SP1 x64 上用 `agent-vm.exe` 启动持久化的 riscv64 Alpine Linux。它是一台尽量接近普通 Linux 主机的虚拟机，不是任务执行或文件同步框架。

> 当前为 **0.5.1**：0.5.0 的交付包在**真实 Windows 7 SP1 x64** 上做过一次端到端验收（原文收录在
> `docs/field-reports/2026-12-20-win7-sp1-x64.md`），结论是"通过（有条件）"，并给出 1 个崩溃类缺陷与
> 6 类文档不符／易用性问题。0.5.1 逐条修掉这些缺陷——命令行句柄继承、配置里被写成 `\\?\` 的绝对路径、
> 二次 `start` 的误导性提示、`inspect` 的拒绝理由、崩溃时没有任何输出的硬崩——内容和镜像本身没有变化。
> 0.5.1 的 exe 还没有回到那台 Win7 机器上复测；复测入口是 `test/report-checks.py`。
> 功能门禁（端到端启动、宿主端口发布、原生 SSH/SFTP、离线工具链与两条交叉编译路径、
> `discard` 空间回收、来宾 `reboot`、备份/恢复、连续启停、Wine win7 冒烟）都在真实 RVVM 来宾上跑过，
> 环境是 Windows 10/11 宿主 + WSL2 构建链。每一项的证据与数字见 `docs/VERIFICATION.md`。
> 第一次接触这个工具：`agent-vm.exe --help` 就是入门手册（命令、参数优先级、退出码）。


## 1. 第一次使用

直接运行一次 exe，会在 exe 同目录生成 `agent-vm.ini`，但**不会启动虚拟机**：

```ini
[vm]
cpus = 2
memory_mib = 2048
disk_size_gib = 8

[paths]
# image = agent-template.img
# disk = disk/agent-template.work.img
```

手工填写 `image` 或 `disk` 后再运行 exe。硬件只保留在这份配置中，不写入硬盘文件。`[ssh] user = root` 是控制台默认登录用户，可选 `key = root-id.pem` 指定标准 SSH 私钥；未配置私钥时原生 SSH 提示密码，不保存明文密码。

### 镜像与工作盘决策

| 配置 | 行为 |
|---|---|
| `image`、`disk` 都为空 | 拒绝启动，不会创建空机器 |
| 只有 `image` | 在 exe 目录的 `disk/` 下创建 `<镜像名>.work.img`，并把 `disk` 写回配置 |
| 只有存在的 `disk` | 直接启动 |
| 只有不存在的 `disk` | 必须有有效 `image`，在该路径创建工作盘，否则拒绝启动 |
| 两者都有 | 已有硬盘优先；硬盘不存在时才使用镜像创建 |

配置中的相对路径以 `agent-vm.ini` 所在目录为基准，不受启动时 shell 当前目录影响。

## 2. 硬件配置

```text
显式命令行 > agent-vm.ini > 内置默认值（2 vCPU、2048 MiB、24 GiB）
```

例如：

```bat
agent-vm.exe run --cpus 4 --memory-mib 4096
agent-vm.exe start --disk-size-gib 32
```

命令行只影响本次运行，不回写硬件默认值。`disk_size_gib` 用于新盘；已有盘只有显式传 `--disk-size-gib` 才扩展，且绝不缩小。若配置或命令行容量小于当前 raw 文件／文件系统逻辑容量，或小于 ext4 实际已用空间的 120%，启动前直接报错。`inspect` 可查看实际已用量和所需最低容量。raw 文件扩展后，来宾启动服务使用 Linux 自带工具（`sfdisk` 归位备份 GPT、`growpart`、`resize2fs`）扩展 GPT/MBR 分区和 ext4。

新模板使用 GPT，旧 MBR 工作盘仍可启动。项目没有隐藏的盘内硬件元数据。

## 3. WSL 式 root 控制台

- 无参数运行且没有现有 VM：前台窗口显示新镜像安装／启动日志，VM 主循环在服务线程后台运行，随后自动连接 root SSH。
- 已有 VM：双击 exe 直接附加当前 root SSH，不启动第二台 VM。
- 退出 shell、关闭 SSH 或关闭窗口：只断开控制台，后台 VM 继续运行。
- 在来宾执行 `poweroff`：正常同步并关闭后台 VM，控制台随后退出。
- 在来宾执行 `reboot`：这台机器被复位、固件重新载入，VM 进程与它的锁保持不变；再次引导完成后 SSH 与控制台自动接回。
  实测时序与前提见 `docs/VERIFICATION.md`（复位依赖一个运行期写出的固件镜像文件，见 `docs/OPERATIONS.md`）。
- 一个全局锁加工作盘锁禁止两个 VM 同时运行；锁文件由 OS 管理，不能删除来“解决占用”。

强杀宿主后，OS 自动释放锁，下次启动会识别陈旧实例记录并重建控制通道。同步磁盘写入、ext4 journal、原子状态文件用于尽量恢复；无法挽回强杀时未落盘的数据，不能承诺零损坏。

## 4. Xshell／Xftp 与网络

```bat
agent-vm.exe start
agent-vm.exe ports
agent-vm.exe stop
```

随后使用：

```sh
ssh root@127.0.0.1
sftp root@127.0.0.1
scp local-file root@127.0.0.1:/root/
```

也可使用 Xshell、Xftp、PuTTY 等标准客户端。来宾直接运行 OpenSSH shell 和 SFTP，root 使用正常 Linux 权限；**没有 `/workspace`、用户白名单、环境白名单、任务 supervisor 或自定义文件归档协议**。

来宾镜像预置完整离线开发环境，因为部署的 Win7 机器不联网：清单里 **458 个包名解析为 2117 个已安装包
（7071.6 MiB）**——下列版本是 0.5.0 交付包在真实 Win7 机器上从来宾里读出来的：
C/C++/Fortran（GCC 15.2.0、Clang 23.1.6、lld/mold、CMake/meson/ninja、cppcheck/gcovr）、
Rust 1.100.1（预置 rustup，含 Windows 与 x86_64 Linux 目标 std，另有 nightly-2026-12-18）+
cargo-audit/deny/nextest/just/hyperfine/mdbook、Go 1.27.5 + gopls/delve/golangci-lint/staticcheck、
Python 3.14.11（scipy/matplotlib/sklearn/statsmodels/dask/opencv/pyarrow、django/fastapi/
sqlalchemy/celery、mypy/black/ruff/pytest 插件、sphinx/mkdocs/poetry）、Node 26.15.1（TypeScript 7、
eslint/prettier/vite 7/tsx + 71 个前端/后端库灌进 npm 离线缓存，所以项目里能 `npm install --offline` 后 `vite build`/`vitest run`）、
Ruby 4.0.10/rspec、PHP 8.5.14 与常用扩展/phpunit、Lua 5.5.1/luarocks、Perl/Mojolicious、
Java 25 + Maven + Gradle、R + gnuplot，以及 PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2（装而不启）。

运行期不需要任何网络安装，也**不为此新增任何常驻服务**（`/etc/run/default` 里没多出东西，实测过）。
另含 `gcompat`、`podman`、`debootstrap`、`qemu` 等兼容与容器能力，以及离线自修复
（0.4.1 起 `apk fix --no-network <包>` 直接可用——本地索引在构建期签名）。默认工作盘 24 GiB（`docs/adr/0006`），
细节与实测见 `docs/OPERATIONS.md`、`docs/VERIFICATION.md`。

网络默认开启用户态 NAT：

- 无宿主 TAP 驱动、无桥接，路由器不会给 VM 分配独立地址。
- 来宾主动 TCP、UDP、ICMP 外连开放。
- 来宾 TCP 监听与未连接 UDP 绑定自动发布到宿主相同 IPv4 地址和端口。
- 来宾 `127.0.0.1:8831` 对应宿主 `127.0.0.1:8831`；`0.0.0.0:8831` 对应宿主 `0.0.0.0:8831`。
- SSH 22 端口没有特殊配置，和其他服务共用自动发布。
- 宿主端口冲突只停止对应来宾服务并记录错误，VM 和其他服务继续运行。

DHCP 67/68 与私有控制通道不发布。代理不保留外部客户端原始 IP；UDP 固定绑定但未连接的客户端 socket 可能被识别为服务。当前自动发布范围为 IPv4。绑定 `0.0.0.0` 的服务可能暴露给局域网，应配置正常认证和来宾防火墙。

## 5. 实例与磁盘

`run` 前台运行；`start` 后台启动、等控制代理可用后就返回（VM 作为独立进程继续运行，调用方不会被迫陪着它等到关机）；`stop` 正常关机；`ports` 显示 TCP/UDP 发布状态和近期冲突。实例命令默认读取同一配置，多实例可显式指定 `--config FILE` 或 `--instance FILE`。`inspect`／`backup`／`restore`／`reset` 都要取工作盘的锁，所以先 `stop`。

```bat
agent-vm.exe inspect --disk disk\agent-template.work.img
agent-vm.exe backup --disk disk\agent-template.work.img
agent-vm.exe restore --disk disk\agent-template.work.img --backup backups\backup-....img
agent-vm.exe reset --image agent-template.img --disk disk\agent-template.work.img --yes
```

工作盘支持稀疏增长、TRIM、排他锁、原子备份／恢复和保留旧盘的重置。锁和 `reset --yes` 仅用于数据安全，不限制来宾权限。

## 6. 构建与文档

```sh
cargo test --no-default-features -- --test-threads=1
python3 tests/test_guest.py -v
scripts/build-rvvm.sh linux
scripts/build-linux.sh /path/to/fw_payload.bin
```

Windows 完整构建只需 LLVM-MinGW、RVVM 和固件，不再需要 libssh2、mbedTLS 或第三方 SSH 客户端库。

详见 `docs/BUILD.md`、`docs/ARCHITECTURE.md`、`docs/OPERATIONS.md`、`docs/TROUBLESHOOTING.md`、`docs/VERIFICATION.md`；设计取舍记录在 `docs/adr/`。
来宾内可以交叉编译：Windows 目标用模板预置的 Debian riscv64 chroot 里的 MinGW-w64，`win7-check` 核对 PE 是否只依赖 Win7 可用的 API；x86_64 Linux 目标用来宾自带的 clang/lld 加预置 sysroot（musl 静态或 glibc 动态）。用法与边界见 `docs/CROSS-BUILD.md`，Windows 的规则与第三方兼容性库（VC-LTL5、YY-Thunks）的取舍见 `docs/WIN7-COMPAT.md`。

项目自有代码采用 GPL-3.0-only，第三方组件保留各自许可证。
