# 故障排查

## 启动与构建

- `rvvm feature requires ...`：使用 `scripts/build-rvvm.sh` 并传入有效固件，完整构建需要 `RVVM_DIR`、`RVVM_LIB_DIR`、`AGENT_VM_FIRMWARE`。
- `bin_objcopy` 未定义：重新运行最新 `build-rvvm.sh`；脚本必须构建完整对象集合并检查 `elf_load` 已归档。
- 工作盘退出码 5：另一个实例仍持有排他锁。不要删除锁文件。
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

## 端口一直是 host-port-conflict-retrying

发布要求宿主侧同名端口可用。`ports` 显示 `host-port-conflict-retrying` 说明来宾在服务正常、只是宿主端口被占：用 `ss -ltnp`（Linux）或 `netstat -ano`（Windows）看谁占着，腾出来后会自动接上，不需要重启 VM。

两种常见情况：

- **宿主端口 <1024 需要特权**：Linux/macOS 上绑定 22/80/443 这类端口需要 root 或 `CAP_NET_BIND_SERVICE`，否则日志里是 `cannot bind host 22: Permission denied`。用管理员权限运行，或把来宾服务改到高端口。
- **WSL2 的 mirrored 网络模式**：端口空间与 Windows 共享，实测在其中绑定 22 会被拒（`Permission denied`，进程是 root、能力完整）。这不是产品缺陷；改用默认的 NAT 模式（`/wsl.conf` 里不设 `networkingMode=mirrored`），或直接在 Windows 上运行。

## 结束不掉的 VM 进程（Windows）

实测出现过这种状态：任务管理器里有 `agent-vm.exe`，工作集只有 10 MB 左右，但 CPU 稳定占满一个核，
`taskkill /F` 与 `Stop-Process -Force` 都说"没有此进程的实例正在运行"却仍然列在进程表里，
它占着的工作盘 `rm` 报 `Device or resource busy`，新的 `start` 报退出码 5（全局锁/磁盘锁被占）。

- 它是什么：一个停在 U-Boot `Hit any key to stop autoboot` 的来宾——客户机没有继续引导，所以内存没有涨起来；
  模拟线程还在自转，所以 CPU 是满的。
- 为什么杀不掉：进程里有线程处于内核态等待时，Windows 的终止请求不会生效；这种对象只能等它自己退出或重启机器。
- 怎么避免：结束 VM 只用 `agent-vm stop`（走控制通道，来宾自己关机），不要用 `taskkill`；
  验收脚本一次只跑一条。`taskkill /IM agent-vm.exe /F` 按映像名杀会连带杀掉**别的**脚本刚启动的后台 VM，
  表现就是 `start` 报"background VM exited during startup: exit code 1"，串口停在 autoboot 处截断——
  这是测试脚手架互相打断，不是启动路径的缺陷（`start` 现在会把子进程 stderr 落到
  `<instance>.start.log` 并在错误里给出退出码含义，见 `docs/VERIFICATION.md`）。

## 磁盘

`inspect` 区分逻辑容量和实际分配。根文件系统挂载时带 `discard`（内核命令行 `rootflags=discard`），所以来宾里删除文件会把空洞立刻归还宿主，`allocated_bytes` 随即下降。批量清理后想做一次彻底回收，用来宾里的 `agent-fstrim`（一次性命令，没有定时任务）。异常关机后先检查 ext4 journal recovery，再用标准 SFTP 抢救文件；必要时停机恢复已校验备份。
