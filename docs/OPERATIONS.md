# 操作手册

## 1. 启动与停止

首次直接运行 exe 只生成同目录 `agent-vm.ini`。填写 `[paths] image` 或 `disk` 后，无参数运行即可启动。硬件默认 2 vCPU、2048 MiB、24 GiB；命令行 `--cpus`、`--memory-mib`、`--disk-size-gib` 优先于配置。

已有 disk 优先于 image；只有 image 时自动在 exe 的 `disk/` 目录创建工作盘并回写路径。disk 不存在且没有有效 image 时拒绝启动。

前台运行：

```bat
agent-vm.exe run --console file
```

后台运行并查看状态：

```bat
agent-vm.exe start --memory-mib 4096 --cpus 4
agent-vm.exe health
agent-vm.exe ports
agent-vm.exe stop
```

实例文件默认与工作盘同目录。实例命令读取同一 `agent-vm.ini` 查找当前 disk；多实例可显式传 `--config FILE` 或 `--instance FILE`。命令行硬件参数仅本次生效，不写入硬盘或配置默认值。

`start` 是"启动并确认"，不是"陪着运行"：它等后台 VM 报告可用的控制通道，打印 `pid/disk/instance` 就返回，
VM 作为自己的进程继续跑。0.5.1 起后台子进程不再继承调用方的标准句柄——在此之前，`$(agent-vm start)` 这类
输出捕获、或 Python `subprocess.run(capture_output=True)`，会一直等到 VM 退出才拿到 EOF（真机验收里量到
14 m 51 s 的"驻留"）。已经在跑的 VM 再 `start` 会直接被告知哪一个在跑：
`agent-vm[Busy]: a VM is already running for <disk> (pid <n>)…`（退出码 5）。

配置中的 `disk_size_gib` 只确定新盘大小；已有盘必须显式传 `--disk-size-gib` 才扩容。容量若小于当前 raw 文件或文件系统逻辑容量，或小于 ext4 实际已用空间的 120%（字节级向上取整），启动前拒绝。`inspect` 输出 `guest_fs_used_bytes` 和 `guest_minimum_120_percent_bytes` 供核对。宿主只扩展 raw sparse 文件，来宾启动时由原生 `sfdisk`（GPT 备份表归位）、`growpart` 和 `resize2fs` 扩展分区和文件系统；不允许缩小。新盘容量验证失败会删除刚创建的半成品。

`--network off` 只用于不需要网络的前台救援。后台管理和自动端口发布需要网络开启。

`stop` 通过私有控制通道请来宾关机，先等实例记录消失（预算 600 秒），再确认那个 VM 进程已经被系统回收（最多 30 秒）——进程退出才代表它对磁盘、日志和锁的句柄都关掉了，所以 `stop` 返回就代表可以再 `start`。等不到时它仍然返回成功，但会打印一行提示。实测（装载完整预置工具链的来宾，
12 核 Windows 宿主，0.3.0）：关机 **6–8 秒**完成，连续 20 次启停全部 `stop rc=0`，并且每次都确认过
没有残留的 VM 进程；串口会依次出现 `The system is going down NOW!`、`Sent SIGTERM/SIGKILL`、
`Requesting system poweroff`、`reboot: Power down`。真实 Win7 SP1 上会更慢，所以预算仍保留 10 分钟。
若仍然超时，先 `agent-vm health` 判断来宾是否还在（`{"ok":true}` 的应答不等于已经执行——见
`docs/VERIFICATION.md` 里 `stream.flush()` 那个缺陷），确实卡住时才结束进程，此时不保证未落盘的数据。
来宾 `reboot` 会复位这台机器并重新载入固件，VM 进程与锁保持不变，SSH 恢复后控制台继续（实测时序见
`docs/VERIFICATION.md`）。

### 1.1 运行期会写出来的文件

| 文件 | 位置 | 生命周期 |
|---|---|---|
| `agent-vm.ini` | exe 同目录 | 首次无参数运行时生成，之后是配置来源。回写 `disk` 时写的是相对本文件的路径，带引号：`disk = "disk/agent-vm.img"`（0.5.1 起不再写 `\\?\…` 绝对形式；不加引号的写法、以及旧版本写进去的那种，在读取时都能正常还原） |
| `<disk>.instance.json` / `.ports.json` / `.start.log` / `.serial.log` | 工作盘旁边 | 前三个在正常关机后清除（`.start.log` 只在启动失败时留下）；这个名字还被上一次运行的句柄握着时（Windows 的删除要等最后一个句柄关闭）改用 `<disk>.instance.json.start.log-<pid>`；`.serial.log` 是本次运行的串口日志——每次 `start` 重新截断，保留供事后排查，用 `--console-log` 可以换位置 |
| `<请求的日志路径>.<pid>` | 只在请求的串口日志打不开时出现 | 上一次运行的日志偶尔还被系统握着；这时 VM 照常启动，串口写到这个带 pid 的同名兄弟文件里，并在宿主诊断输出里说明写了哪里 |
| `<config 目录>/agent-vm.global.lock`、`<disk>.lock` | 配置目录 / 工作盘旁边 | 由 OS 管理的强制锁，进程结束时释放；不要手工删 |
| `agent-vm-<版本>.fw.bin` | **exe 同目录**（不可写时退到系统临时目录） | 只在 VM 运行期间存在，机器释放时删除 |

最后一条是 `reboot` 的实现前提：固件内嵌在 exe 里，但 librvvm 的复位路径要从**文件**重新载入冷启动镜像，
所以运行期会把它实体化一次。两处都不可写时不会报错退出，而是退回"只往内存写一次"的老行为，并在启动时打印一行
说明——这种情况下来宾 `reboot` 不会二次引导（`stop`/`start` 仍然正常）。多实例并发时同名文件按版本命名、
内容一致，因此共用无害；本项目同时只允许一个 VM，不会互相覆盖。

### 1.2 性能相关的两项设置

`[vm]` 里还有两项影响速度而不是容量：

- `jit_cache_mib`（默认 32；命令行 `--jit-cache-mib N`）：rvJIT **每个 vCPU** 的代码缓存，单位 MiB，是宿主侧
  已提交的内存（×vCPU）。写满不是错误——剩下的代码块会静默退回解释器执行，所以大项目编译（Rust/C++）时它值得
  调大；填 `0` 表示沿用 RVVM 自带的 16 MiB，上限 1024。
- `disk_writeback`（默认 `false`；命令行 `--disk-writeback`）：工作盘是否放弃 write-through。默认的 sync 语义是
  "来宾确认写入 = 宿主已经拿到"；关掉后宿主页缓存吸收来宾写入，磁盘密集负载明显更快，代价是宿主进程被
  **强杀**时丢更多未落盘数据。正常 `stop` 与来宾 `poweroff` 不受这个开关影响（关机路径自己 `sync`）。

两者的实测差值记在 `docs/VERIFICATION.md`，不要凭印象调。

## 2. WSL 式控制台

无参数启动会保留窗口。新镜像阶段持续镜像串口日志；SSH 就绪后自动打开 root 控制台。已有 VM 时直接附加，不创建第二个实例。`[ssh] user = root` 和可选 `key` 仅用于这个原生客户端，不限制 Xshell/Xftp。

关闭控制台或执行普通 `exit` 不停止后台 VM。来宾 `poweroff` 正常关机后窗口退出。**来宾 `reboot` 会复位这台机器
并重新载入固件**：VM 进程、实例记录与磁盘／全局锁都不变，二次引导完成后 SSH 重新可用、控制台继续镜像串口，
不需要 `stop` + `start`（实测时序见 `docs/VERIFICATION.md`）。`boot_id` 会变，这是判断"真的重新引导过"的依据。
控制台不应被当成服务本身。

宿主被强杀后不要删锁；OS 会释放。再次运行会检查实例记录、控制通道和磁盘锁，清理陈旧记录后启动。下次 ext4 journal recovery 是正常恢复过程，但未落盘数据无法保证保留。

## 3. 原生 SSH 与 SFTP

来宾 sshd 的 22 端口启动后自动出现在宿主相同地址和端口：

```sh
ssh root@127.0.0.1
sftp root@127.0.0.1
scp ./local-file root@127.0.0.1:/root/
```

Xshell 新建普通 SSH 会话，Xftp 新建普通 SFTP 会话，主机填 `127.0.0.1`、端口填 `22`。无需 agent 专用插件、私钥文件参数、主机指纹文件或“导入工作区”命令。

来宾配置不再限定 `/workspace`、不限制 root 的目录，也不限制 SSH 用户名单。密码和密钥是否可用由模板中配置的 Linux 账户与 OpenSSH 决定。宿主首次连接出现标准 OpenSSH 主机密钥提示时，使用客户端自身机制处理。

## 4. 离线开发环境与兼容层

部署机不联网，所以开发工具在模板里一次装全，运行期不需要任何安装动作。预置内容与理由见 `docs/BUILD.md` 第 4 节；清单包名由 `python3 image/check-packages.py` 对着官方 riscv64 索引校验。

来宾里已经可用、且**不会开机启动**的能力：

```sh
# 预编译 glibc 二进制（例如第三方 agent 或 SDK 自带的可执行文件）
gcompat /opt/vendor/tool --version

# 容器：镜像从本地 tar 导入，无需网络
podman load -i /root/images/debian-13.tar
podman run --rm -it debian:13 bash

# 需要 apt/glibc 生态时，在来宾里构建 Debian chroot
#   构建模板时先用 debootstrap --make-tarball 备好缓存，运行期即可完全离线
debootstrap --unpack-tarball /root/debootstrap/trixie.tar.gz trixie /chroot/trixie

# 跨架构运行 x86/arm 二进制（模拟执行，性能有限）
qemu-aarch64 ./arm-binary

# 需要临时起服务时手动启动，不要 enable
redis-server --daemonize yes
```

`agent` 账户已有 `subuid`/`subgid` 区间，rootless 容器可直接使用。若模板以 `AGENT_APK_OFFLINE_CACHE=1` 构建，`/opt/agent-apk-cache` 里存有已安装包的 `.apk` 与索引，误删文件后可以离线 `apk fix --no-network --allow-untrusted <包>` 恢复（本地索引没有签名，不带这个标志会被跳过）。

### 4.1 交叉编译（两条已预置的路线）

完整用法见 `docs/CROSS-BUILD.md`。要点：

```sh
x86_64-w64-mingw32-gcc -D_WIN32_WINNT=0x0601 -static \
    -Wl,--subsystem,console:6.1 a.c -o a.exe && win7-check a.exe   # Windows 7 x64
x86_64-linux-gnu-gcc a.c -o a.x86_64 && qemu-x86_64 ./a.x86_64   # x86_64 Linux（默认 -static）
GOOS=linux GOARCH=amd64 go build -o a.linux                          # Go 自带全部目标
```

chroot 里的编译器是 glibc 程序，来宾是 musl，因此这些命令是 `chroot-tool` 包装；
它们要求把宿主目录 bind 进 chroot（`/etc/fstab` 预置 `/tmp`、`/home`、`/root`，
当前工作目录由 `agent-chroot-prepare` 补，需要 root）。要 apt/glibc 生态就 `agent-cross`。

### 4.2 Rust

`cargo`/`rustc` 默认指向模板预置的 rustup 工具链（`/opt/rustup`，记录在
`/etc/agent-rust-toolchains.txt`），`/usr/bin` 下发行版自带的 rust 保留为后备。
产出 Win7 可用的 Rust 程序要走 nightly 的 tier-3 目标：

```sh
cargo +nightly-2026-12-18 build --release \
    --target x86_64-win7-windows-gnu -Z build-std=std,panic_abort
```

### 4.3 断网带来的两个日常限制

- **时间**：没有 NTP，时钟随宿主关机而漂移。构建时间戳、证书校验、SSH 主机密钥都会
  受影响。每次开机后核对一次：`date`；纠正用 `date -s '2026-11-30 12:00:00'`
  （或从宿主同步：`ssh` 会话里 `date -s "$(date -u '+%Y-%m-%d %H:%M:%S')"`）。
  需要长期准确再考虑本地时间源，默认不装任何对时守护进程。
- **暴露面**：来宾服务发布到宿主的同一地址，`0.0.0.0` 监听会被局域网看到；sshd 配置
  里 `PasswordAuthentication yes` + `PermitRootLogin yes` 是为断网单机方便。只要这台机器
  接了局域网，就应当只留密钥：在 `/etc/ssh/sshd_config.d/agent.conf` 里改为
  `PasswordAuthentication no` 并确认 `/root/.ssh/authorized_keys` 已有公钥，然后
  `/etc/init.d/sshd restart`。
- **chroot 里没有包管理器可用**：`/opt/debian-mingw` 是构建期产物，apt 的下载缓存已在
  构建结束时清空，运行期 `apt-get install` 会失败（也没有网络）。要在来宾里另建 chroot，
  需要在构建模板时用 `debootstrap --make-tarball` 把基座缓存一并放进去，或保留 `.deb` 与
  `apt` 缓存；这两条都会增加体积，默认不做。需要 glibc 生态的其他包时，正确做法是在
  构建机上重新生成 chroot，而不是在断网来宾里安装。

### 4.4 依赖从哪来：已预置的两层缓存，和没有缓存的那些（0.4.0）

预置分两个层次，界限要写清楚，否则容易误以为"断网什么都能装"：

- **系统包（apk）**：`image/agent-dev-packages.txt` 里的东西已经装进文件系统，运行期不需要网络。
  0.4.1 把 C/C++ 与科学计算的常用件补上了：POCO、RocksDB、ASio/RapidJSON/cxxopts/inja/cereal/msgpack/libwebsockets、
  FLINT/nlopt/GLPK/PARI/udunits（GDAL/HDF5/NetCDF/OpenBLAS/SuiteSparse/ARPACK/FFTW/Armadillo/Eigen/oneTBB/VTK
  本来就在盘上，只是之前没人说清），以及 Python 侧的 xarray/GDAL 绑定/reportlab/textual/cython/maturin。
  **C/C++ 调试能力**：clang 的 ASan/UBSan 靠 `compiler-rt` 现在是可用的（`-fsanitize=address` 实测能报出堆越界）；
  这个发行版的 **gcc 不带 libasan/libubsan**，所以 GCC 路线的 sanitizer 不可用——要 sanitizer 就用 clang。
  C++ 测试框架除 gtest/gmock 外补了 Catch2 3 与 doctest。
  另外 `/opt/agent-apk-cache` 存了每个已装包的 `.apk` 与本地索引，所以误删文件可以离线修：
  ```sh
  apk fix --no-network <包>
  ```

  **0.4.1 起这条不需要任何额外标志**：构建期给本地索引签了名（密钥对随仓库固定在 `image/keys/`，
  签名确定，不影响模板可复现）。0.4.0 及之前的镜像里索引没签名，同一个命令必须写成
  `apk fix --no-network --allow-untrusted <包>`——实测不带标志时 apk 打印 `(1/1) [APK unavailable, skipped]`，
  文件不会回来。两种写法在 0.4.1 上都可用，所以验收脚本先试不带标志的那个。
  它仍然不提供"装新包"的能力——缓存里只有清单里那些包。
- **Node**：分两层。全局 CLI（`eslint`、`prettier`、`tsc`（TypeScript 7）、`vite` 7、`tsx`、
  `nodemon`、`c8`、`ncu`、`http-server`）装在 `/usr/local`；前端项目库（react、vue、svelte、
  tailwind 3、zustand、redux-toolkit、axios、zod、vitest、mui、antd…共 51 个，连同依赖）**不预铺
  node_modules**，而是灌进 npm 的离线缓存。项目里这样用：

  ```sh
  npm install --offline react@19.3.1 react-dom@19.3.1 vite@7.3.8 @vitejs/plugin-react@5.2.0 \
      tailwindcss@3.4.17 postcss@8.5.34 autoprefixer@10.7.1 zustand@5.1.0 axios@1.21.1 zod@4.6.7
  ```

  `--offline` 表示只用缓存，不碰网络。样式那条链是 v3（postcss+autoprefixer）：Tailwind 4 的核心
  `lightningcss` 只发布 11 个平台的原生绑定，没有 linux-riscv64，实测在来宾里 `vite build` 直接抛错，
  所以这里不用 4.x。已装版本记在镜像的 `/etc/agent-npm-packages.txt`（全局）
  与 `/etc/agent-npm-offline.txt`（缓存），清单源文件在 `image/`。不加版本号时 npm 会用缓存里的
  元数据挑"最新"，可能挑到一个只发布 x86 原生绑定的版本（vite 8 就是这样）——所以**写清版本**。
  想加新库就在构建期改清单重新灌缓存；`pnpm`/`yarn` 用的是各自的 store，不在这里。
- **命令名与发行版不同 defaults**：Alpine 把多版本工具按带版本的名字装（`luarocks-5.5`、`busted-5.5`、
  `go-task`，而且 `/usr/bin/lua` 归 Lua 5.1）。因为这份镜像里的 Lua 模块是 `lua5.5-*` 那一套，
  provisioning 在 `/usr/local/bin` 放了约定名入口：`lua`/`luac` → 5.5，`luarocks`/`busted` → 5.5，
  `task` → `go-task`。这些只是符号链接，不增加进程，也不改 PATH。
  反过来有一个包**没有**可用入口：`perl-image-exiftool` 在 v3.24/3.25 riscv64 的 `.apk` 里不含任何
  `/usr/bin` 文件，所以清单里不装它——需要读图片元数据用 `perl -MImage::ExifTool`。
- **没有预置的缓存**：Python 的 `pip`、Rust 的 crates.io、Go 的 module cache、Maven 的 `~/.m2`、
  RubyGems、CPAN、composer。这些项目的**依赖**要么已经以系统包形式存在（numpy/pandas/scipy、
  gopls、ruby-rspec…），要么需要在联网机上先取回来：`pip download` 带 wheel、`cargo vendor`、
  `GOMODCACHE` 打包传进来、`mvn -o` 配本地仓库。原因是它们体量太大（一套常见 crates/依赖闭包
  就是几 GB），默认塞进镜像会把"随取随用的开发机"变成"半个仓库"。

### 内核与网络能力（0.3.1）

来宾内核的相关开关一律 **built-in**，因为镜像里没有 `/lib/modules`——写成模块等于不存在
（`modprobe` 会报 `can't change directory to '/lib/modules'`）。所以这些在来宾里直接可用：
TUN/TAP（`ip tuntap add`）、bridge 与 veth（`ip link add type bridge` / `... type veth peer name ...`）、
WireGuard（`ip link add type wireguard`）、nftables（含 `masquerade`）与 `iptables`——它是 nf_tables 后端，
NAT/MASQUERADE 需要的 xt 目标同样已内置。配套预置 `nftables`、`iptables`、`wireguard-tools`、`ethtool`。
容器路径本来就是 rootless podman + `passt`（不依赖 TUN），需要网桥时上面的东西也够。
这一条由 `test/caps-check.sh` 在真实来宾里实测，不靠文档承诺。

## 5. 任意网络服务

例如在 SSH shell 中启动：

```sh
python3 -m http.server 8831 --bind 127.0.0.1
```

随后宿主浏览器直接访问 `http://127.0.0.1:8831/`。改为 `--bind 0.0.0.0` 后，宿主监听地址也相应为 `0.0.0.0:8831`。无需修改启动参数或重启 VM。

`ports` 每行依次显示：协议、来宾地址、宿主地址、状态和可选错误。宿主端口被占用时，该服务显示 `host-port-conflict-retrying` 并每两秒重试绑定；来宾里的服务继续运行，不会被停止。等宿主端口空出来（例如占用它的程序退出）就会自动发布，无需重启 VM。

`start` 返回之后的头几秒里 `ports` 可能还是空的，这不是失败：发布器的工作是发现来宾**正在监听**的 socket，而来宾的 sshd 在 `agent-control` 之后才起。脚本里要等"某一行出现且状态是 published"，不要拿第一次查询的空列表当结论（`test/final-check.sh` 与 `test/run-cli-checks.sh` 都把这个等待写成了守卫，等不到就以 rc=3 退出并打印 `ports`，避免把时序当成产品结果）。

## 6. 控制台

`--console file` 把启动和代理诊断写入**工作盘旁边**的 `<disk>.serial.log`（默认按盘命名，同一目录里的多张盘不会互相抢一个日志文件；显式 `--console-log` 优先）。`--console stdio` 用于前台安装和救援。`--console stdio` 只把串口**输出**接到当前终端（固件、内核、OpenRC 与来宾内核日志），用于前台安装和看启动现场；它不接收输入，因此不能用管道向来宾 shell 喂命令。需要来宾 shell 时用无参数启动或 `agent-vm.exe`（附加原生 SSH 控制台）。固件阶段的 U-Boot 提示符会消耗输入，所以别在启动早期向 stdio 写东西。`--console-log-limit-mib 0` 表示不限制日志大小，默认 16 MiB。

## 7. 磁盘

### 来宾里的交换空间（0.3.1）

工作盘**首次启动**时创建并启用 2 GiB 的 `/swapfile`，之后每一次启动都重新启用（包括第二次启动同一张盘、
以及来宾 `reboot` 之后）。它计入文件系统已用空间，所以 `inspect` 的 `guest_fs_used_bytes` 会比没有 swap 时高约
2 GiB——启动前的 120% 容量校验用的正是这个数，调 `disk_size_gib` 时把它算进去。大小在构建模板时由
`AGENT_SWAP_MIB` 决定（`0` 表示完全不创建）。这不是常驻服务：只有开机时一次 `swapon`。

```bat
agent-vm.exe inspect --disk agent-work.img --hash
agent-vm.exe backup --disk agent-work.img --backups backups
agent-vm.exe verify --backup backups\backup-....img --sha256 EXPECTED_HEX
agent-vm.exe restore --disk agent-work.img --backup backups\backup-....img
agent-vm.exe reset --template agent-template.img --disk agent-work.img --yes
```

先正常停止 VM 再操作：这些命令都要取工作盘的锁，VM 正在使用这张盘时它们以退出码 5 拒绝，并在消息里说明先
`stop`（只想看运行中的剩余空间用 `health`，它带 `disk_free_bytes`）。恢复保留 `pre-restore`，重置保留
`pre-reset`——留下的旧盘按实际写入占盘（默认模板的工作盘约 13.7 GiB），确认新盘可用之后再删。`--ephemeral` 创建临时副本
（`<disk>.ephemeral-<pid>`）并在退出时删除；副本是把整张盘克隆出来得到的，所以**启动之前的准备时间和工作盘
的实际占用成正比**（实测 16 GiB 盘约 2 分钟，这期间来宾还没开始引导）。`start` 的验证预算因此分两种：需要现场
准备盘的启动给 600 秒，已有工作盘的普通启动给 120 秒（后者保持短，坏掉的 VM 要尽快报出来）。超时路径会结束
那个子进程，并把它留下的临时副本和锁一起删掉——被强制结束的进程不会自己做清理。

工作盘是稀疏文件：来宾里删除文件默认**不会**缩小宿主上的文件。模板把根文件系统挂载成
带 `discard`（内核命令行 `rootflags=discard`，`/etc/fstab` 同步），删除会即时把空洞归还
宿主，`agent-vm.exe inspect --disk …` 的 `allocated_bytes` 随即下降。批量清理之后想做
一次彻底回收，用来宾里的 `agent-fstrim`（它是一次命令，不是定时任务）。关闭 discard 的
办法是从内核命令行去掉 `rootflags=discard`；代价是工作盘只增不减，直到 `backup`/`reset`。

日常文件迁移应使用 Xftp/SFTP，不要再从正在写入的虚拟盘中手工复制文件系统映像。

`start` 会等待后台 VM 报告可用的控制通道；失败时错误里带上退出码含义、子进程最后一条诊断和 `<instance>.start.log` 的路径（成功启动时该文件会被删除）。这个名字还被上一次运行的进程握着时（Windows 要等最后一个句柄关闭才真正删除）改用 `<instance>.start.log-<pid>`，不会再报 `create startup log … 拒绝访问 (os error 5)`。

## 8. 退出码

2：用法；3：配置；4：I/O；5：磁盘占用；6：超时；7：RVVM 后端；8：完整性；9：未支持；10：来宾控制协议；130：用户中断。

`run` 只有两种正常结束：来宾自己 `poweroff` 是 0；被外部要求停下（`agent-vm stop`、控制台 Ctrl-C、
关闭事件）是 130。`start` 的后台子进程同理，但它已经和调用方分开，`stop` 才是正常结束方式。

进程自己崩掉时不再留下一个裸的 Windows 异常状态：0.5.1 起未处理的异常会先写出一行
`agent-vm[Backend]: unhandled exception 0xc0000005 access=… address=… rip=… image_offset=…`（写到 stderr，
后台 VM 的那条就是它的 `<instance>.start.log`），然后以 7 退出。`image_offset` 是出错指令在本镜像里的偏移，
用它可以在同一个 PE 上定位到具体代码。`agent-vm crash-probe` 就是用来确认这条路径可用的（在 Unix 上它照常
以 SIGSEGV 结束）。退出码不在这个表里、也不是 0 或 130 的数值（例如 `0xC0000005`）说明这一版没有接住那次崩溃。

