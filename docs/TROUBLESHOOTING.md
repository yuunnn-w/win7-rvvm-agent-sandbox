# 故障排查

## 启动与构建

- `rvvm feature requires ...`：使用 `scripts/build-rvvm.sh` 并传入有效固件，完整构建需要 `RVVM_DIR`、`RVVM_LIB_DIR`、`AGENT_VM_FIRMWARE`。
- `file serial initialization failed for console log <路径>`：文件控制台打不开那个路径，**并且**连备用的
  `<路径>.<pid>` 也打不开。0.3.0 之后宿主会自动创建日志所在目录；请求的日志被系统暂时握着（上一轮刚停下）
  时不会失败，而是把这一轮写到带 pid 的兄弟文件并说明。更早的构建里，显式传 `--console-log 已有目录/serial.log`
  或先建好目录。这条错误只会让 `start` 报 rc=7 并留下 `<instance>.start.log`，里面有 OS 的错误码。
- `bin_objcopy` 未定义：重新运行最新 `build-rvvm.sh`；脚本必须构建完整对象集合并检查 `elf_load` 已归档。
- 工作盘退出码 5：另一个实例仍持有排他锁。不要删除锁文件。
- **实例记录被删掉、VM 还在跑**：这时 `stop`（不带参数或按 `--instance-file`）都找不到它（rc=4），因为记录就是
  通往控制通道的把手。别去猜 pid：从来宾里执行 `/sbin/poweroff`（或 SSH 进去执行）——来宾会正常关机，宿主进程
  自己结束，锁和磁盘都会干净释放。反过来，用任务管理器强杀会造出一个系统结束不掉的进程（见下面"不可回收"一节）。
- 在来宾里安装 NAT 规则（`nft add rule … masquerade`，或 `iptables -t nat -A POSTROUTING -j MASQUERADE`）时，
  **承载这条命令的那条 SSH 连接有时会被打断**（表现为命令停住不返回，或 `Connection closed by remote host`）。
  规则本身是装上的：重连后用 `nft list table …` / `iptables -t nat -S` 能看到；来宾之后的连通性和新连接都正常
  （实测网关、公网、宿主三向 `ping` 全通）。处理方式：重连一次；批量改规则时用脚本一次执行完，不要逐条交互。
  这条已作为 0.3.1 的已知限制记在 `docs/VERIFICATION.md`（未归因到具体原因）。
- Windows 宿主需要 NTFS 和可用 JIT 内存。Linux/Wine 结果不等于真实 Win7。

## SSH/SFTP

先执行 `agent-vm health`，再查看串口日志与 `agent-vm ports`。确认来宾 sshd 已启动、22 端口已发布、账户有有效密码或授权密钥。

标准客户端第一次连接会询问主机密钥，克隆盘也会保留自己的密钥。密钥变化应通过串口核实后使用 OpenSSH/Xshell 自带方式更新，不再有项目的 `--trust-on-first-use`。

如果 SFTP 失败但 SSH 可登录，检查来宾 OpenSSH `Subsystem sftp` 配置和 `/usr/lib/ssh/sftp-server` 是否存在。项目代理不参与 SFTP 目录或权限判断。

## 端口

`ports` 为空通常表示来宾代理尚未启动、来宾还没有监听服务，或控制通道尚未连通。

- `Connection refused`：查看目标端口是否处于 `published`，以及来宾进程是否仍存活。
- `guest-stopped-host-conflict`：宿主同端口已被占用，对应来宾服务已收到 SIGTERM。释放宿主端口后重新启动来宾服务。
- 非占用类宿主绑定错误只记录并重试，不主动停止来宾服务。
- UDP 只发布远端为空的绑定 socket。固定绑定的未连接 UDP 客户端可能被误认为服务，这是自动发现的固有歧义。

## 磁盘容量被拒绝

启动或扩容报 `configured disk size ... is too small` 时，先运行 `inspect --disk FILE`，比较当前 raw 长度、`guest_fs_total_bytes`、`guest_fs_used_bytes` 和 `guest_minimum_120_percent_bytes`。提高配置 `disk_size_gib` 或显式传更大的 `--disk-size-gib`。程序不会自动缩小、截断或重格式化磁盘。若错误来自非默认分区，解析器会读取 MBR/GPT 实际偏移；不支持的非 ext4 文件系统只能按 raw 长度检查，必要时在来宾中确认容量。

**换到 0.4.0 的模板时最常见的一条**：0.3.1 及之前生成的 `agent-vm.ini` 里写着 `disk_size_gib = 16`，
而 0.4.0 的模板 raw 是 24 GiB（预置内容到 12.49 GiB，加上首启的 2 GiB swapfile 后 120% 门禁需要
17.39 GiB，16 GiB 已经放不下，见 `docs/adr/0006`）。这时 `create` 会拒绝并**删掉刚复制出来的半成品盘**
（错误里带 `new work disk was rejected; removed incomplete disk`），不会留下坏盘。处理办法是把 ini 里的
`disk_size_gib` 改成 24，或者删掉 `agent-vm.ini` 让新版 exe 重新生成一份；已有的 16 GiB 工作盘仍然可以
继续用，需要变大就 `agent-vm run --disk-size-gib 24`（只扩不缩，来宾内 `agent-growdisk` 消费）。

## 端口一直是 host-port-conflict-retrying

发布要求宿主侧同名端口可用。`ports` 显示 `host-port-conflict-retrying` 说明来宾在服务正常、只是宿主端口被占：用 `ss -ltnp`（Linux）或 `netstat -ano`（Windows）看谁占着，腾出来后会自动接上，不需要重启 VM。

两种常见情况：

- **宿主端口 <1024 需要特权**：Linux/macOS 上绑定 22/80/443 这类端口需要 root 或 `CAP_NET_BIND_SERVICE`，否则日志里是 `cannot bind host 22: Permission denied`。用管理员权限运行，或把来宾服务改到高端口。
- **WSL2 的 mirrored 网络模式**：端口空间与 Windows 共享，实测在其中绑定 22 会被拒（`Permission denied`，进程是 root、能力完整）。这不是产品缺陷；改用默认的 NAT 模式（`/wsl.conf` 里不设 `networkingMode=mirrored`），或直接在 Windows 上运行。

## 结束不掉的 VM 进程（Windows）

**现在的行为**：来宾关机后，宿主侧的 VM 进程在释放虚拟机、删除实例记录、释放锁之后**直接向操作系统请求结束自己**
（不再走 C 运行时退出路径）。这是 0.3.0 增补里修的缺陷：在此之前，一个已经 `reboot: Power down` 的来宾会留下
一个进程——实例记录已删除、常驻约 12 MB、一个线程占满一个核，而且 `taskkill /F` 与 `Stop-Process -Force`
都结束不了它（返回"没有此进程的实例正在运行"）。这样的进程仍占着磁盘锁与全局锁，于是下一次 `start`
报退出码 5（Busy）。实测里见过三个这样的进程存活了近 10 小时、累计 CPU 3.3 万秒。

如果还是看到一个杀不掉、CPU 恒定的 `agent-vm.exe`，那是另一种情况：**来宾停在 U-Boot
`Hit any key to stop autoboot`**，从未继续引导（所以内存不涨、CPU 满）。它同样占着锁。

这类进程的真实代价（2026-11-30 实测）：一次长时间验证里攒下 5 个这样的进程，每个稳定占满一个核
（10 秒墙钟 = 10 秒 CPU），累计 5.8 万 CPU 秒，在一台 12 核宿主上相当于常驻少掉 5 个核——
同一批测试的"启动到就绪"因此从 13-16 秒变成 20-22 秒。`taskkill /F` 与 `Stop-Process -Force`
都会报告成功或"没有此进程的实例正在运行"，但进程仍在：**只有注销/重启机器能清掉**。
所以：结束 VM 只用 `agent-vm stop`，不要用 `taskkill`，一次只跑一个 VM；
0.3.0 之后 `stop` 会等进程被系统回收，实测连续 20 次启停之后残留数为 0。

脚本里尤其不要用 `taskkill /IM agent-vm.exe /F`：它按映像名杀，会连带杀掉**别的**脚本刚启动的后台 VM，
表现就是 `start` 报"background VM exited during startup: exit code 1"、串口停在 autoboot 处截断——
这是测试脚手架互相打断，不是启动路径的缺陷（`start` 会把子进程 stderr 落到 `<instance>.start.log`
并在错误里给出退出码含义，见 `docs/VERIFICATION.md`）。

## 测量空间回收之前：先看宿主目录有没有 NTFS 压缩

如果工作盘所在的目录带**目录级压缩**（Windows 资源管理器里文件夹属性上的"压缩内容以节省磁盘空间"，
或 `fsutil`/`Get-Item .).Attributes` 显示 `Compressed`），那么放进去的 `.img` 会是**压缩文件而不是稀疏文件**：

- `inspect` 的 `allocated_bytes`（来自 `GetCompressedFileSizeW`）会明显小于文件系统里真正在用的字节数——
  实测一个 `guest_fs_used_bytes=11.1 GB` 的 16 GiB 盘在这里只报 6.5 GB；
- 在压缩文件里写 1 GiB 零，`allocated_bytes` 几乎不变（零跑压缩后不占空间），删掉它也看不出回收；
- 于是 `discard`/`fstrim` 的效果**在这种目录里不可测**，不是产品问题。

要测空间回收，把模板与工作盘放在**未压缩**的目录里（用 `compact /u /s:DIR` 清掉，或换一个目录，
复制时用 `cp --sparse=always` 保持稀疏）。判断方法：`Get-Item` 的属性里没有 `Compressed`，
且 `du -k` 与 `inspect` 的 `allocated_bytes` 一致地随写入增长、随删除回落。

## 磁盘

`inspect` 区分逻辑容量和实际分配。根文件系统挂载时带 `discard`（内核命令行 `rootflags=discard`），所以来宾里删除文件会把空洞立刻归还宿主，`allocated_bytes` 随即下降。批量清理后想做一次彻底回收，用来宾里的 `agent-fstrim`（一次性命令，没有定时任务）。异常关机后先检查 ext4 journal recovery，再用标准 SFTP 抢救文件；必要时停机恢复已校验备份。
