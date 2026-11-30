# 架构设计

## 1. 分层

```text
agent-vm run/start
  ├─ 磁盘锁、稀疏模板和 RVVM 生命周期
  ├─ 用户态 NAT：来宾正常主动联网
  ├─ 私有 TCP 控制转发：宿主 127.0.0.1:随机端口 → 来宾 18773
  └─ Publisher：扫描结果 → 宿主同地址/同端口监听 → 控制隧道 → 来宾 socket
                                      │
                                      └─ Xshell/Xftp → 宿主 22 → 来宾 sshd/SFTP
```

SSH/SFTP 只使用自动发布产生的数据隧道，不需要控制协议参与会话内容、权限或文件操作。

## 2. 用户态网络

RVVM 的 `tap_user` 在宿主用户空间完成 DHCP、NAT、TCP/UDP/ICMP 与宿主 socket 转换。来宾有私有 DHCP 地址，但没有宿主 LAN 的独立 DHCP 租约；不需要桥接或 TAP 驱动。

默认 `on` 对应普通上游 NAT 行为。旧 `isolated` 状态化出口补丁已删除。`off` 不创建 NIC，也不提供后台 `start` 所需的控制通道。

## 3. 私有控制通道

宿主先保留一个 `127.0.0.1:0` 端口，C shim 用 RVVM `tap_portfwd` 将其转发到来宾 `18773`。该端口不自动发布，也不要求来宾 sshd 存在。

协议只有两类：

- 小 JSON 请求：`enumerate`、`health`、`poweroff`、冲突服务的 `kill`。
- 二进制数据隧道：`connect`，后续承载 TCP 字节流或带长度的 UDP 数据报。

没有 shell、任务、Base64 stdin、tar、SFTP 或业务凭据字段。宿主私钥、来宾 SSH 主机密钥和 Xshell 配置都不进入该通道。

## 4. 自动发布

宿主约每 750 ms 请求来宾监听列表：

- `/proc/net/tcp` 中状态为 `0A` 的 IPv4 `LISTEN`；
- `/proc/net/udp` 中远端地址和端口均为空的 IPv4 绑定。

排除 DHCP 67/68、控制端口和主动连接的 UDP socket。来宾 loopback 地址保持为宿主 loopback；其他来宾绑定地址映射为宿主 `0.0.0.0`。

宿主接受 TCP 连接后，通过控制通道让来宾代理连接目标监听地址；UDP 则由来宾代理创建本地数据报 socket。来宾仅监听 `127.0.0.1` 时，由代理在来宾内部代连，因此普通 NAT 的固定端口转发不能替代这层代理。

同一服务重启但地址和端口不变时，新连接会使用新的来宾 socket。旧 TCP/UDP 会话不能承诺跨进程重启保留。

## 5. 端口冲突

宿主 `bind()` 返回 `AddrInUse` 时：

1. 宿主记录地址和错误；
2. 来宾代理通过 socket inode 查找持有进程；
3. 发信号前再次确认 socket 仍由该进程持有；
4. 向目标服务进程发送 `SIGTERM`；
5. 虚拟机、私有控制和其他服务继续运行。

`ports` 保留近期冲突记录。错误也写入串口／来宾代理日志。这个错误由代理产生，不伪装成来宾程序自己的 `bind()` 错误。

非“地址已占用”的绑定错误不会停止来宾服务，只记录并重试。

## 6. 原生 SSH 与权限

来宾 OpenSSH 启用公钥、密码、root 登录、TCP 转发、隧道和 X11；实际能否认证仍取决于账户密码／密钥。SFTP 使用 OpenSSH 自带 subsystem。

项目不设置 chroot、目录映射、命令白名单或文件归档检查。登录 root 后即为正常的 Linux root。宿主仅开放用户实际监听的端口，不替代 SSH 认证。

## 7. 配置、实例与启动决策

无参数 exe 读取同目录 `agent-vm.ini`。文件不存在时生成 `[vm]` 默认 2 vCPU、2048 MiB、16 GiB 和空的 `[paths]` 示例，然后退出。已有文件但没有任何 image/disk 来源时拒绝启动。

硬件只来自显式命令行、配置文件和内置默认值，依次覆盖；不写入工作盘。配置相对路径以配置目录为基准。只有 image 时派生 `disk/<镜像名>.work.img` 并原子回写 disk；已有 disk 总是优先于 image；缺失 disk 且 image 不存在时拒绝启动。

新模板是 GPT，旧 MBR 盘保持兼容。`--disk-size-gib` 是显式 raw 扩容请求，不缩小；来宾启动服务用原生 Linux 工具消费新增空间。

启动前按 MBR/GPT 分区偏移读取 ext4 超级块，`used = total_blocks - free_blocks`，包含文件系统元数据且不把稀疏空洞计入。配置与命令行容量若小于 raw 文件、文件系统逻辑容量或已用空间的 120%（向上取整），拒绝启动。最终启动锁下再次校验；新建盘失败会清理半成品。

## 8. 实例、控制台与恢复

`run` 持有全局锁与磁盘锁，RVVM 事件循环在服务线程运行；`start` 派生后台 `run`。无参数 exe 在已有实例时只附加原生 root SSH；新实例显示串口日志后附加 SSH。控制台不是服务，关闭它不会关机。

来宾的 `poweroff` 与 `reboot` 都落到同一个 syscon 设备：`SYSCON_POWEROFF` 调 `rvvm_reset_machine(m,false)`，
`SYSCON_RESET` 调 `rvvm_reset_machine(m,true)`——都只是设置 `power_state` 并唤醒事件循环，真正的处理在
`rvvm_eventloop_tick` 里：poweroff 把机器摘掉（事件循环返回），reset 则 pause harts →
`rvvm_reset_machine_state()`（重置设备、**从 `machine->fw_file` 重新载入固件与内核**、重置 CPU 状态、
再 spawn harts）→ 继续运行。因此宿主不需要"复位后再进事件循环"，但它必须让 librvvm 拿到固件文件：
我们只把内嵌字节写进来宾 RAM 时，`fw_file` 为空，复位等于在第一次引导留下的脏内存上重跑固件，
表现就是停在 `reboot: Restarting system` 之后再无输出。现在的做法是把内嵌固件实体化成文件并调用
`rvvm_load_firmware`（首次加载由 `rvvm_start_machine` 走同一条路径），机器释放时删掉该文件。
`reboot` 的实测时序见 `docs/VERIFICATION.md`。

实例记录包含 PID、控制端口与工作盘路径，但仍需真实健康检查（记录里的磁盘只用于 `stop` 之后确认该盘的锁已归还，不作为存活的证据）；强杀留下的记录被清理，OS 自动释放锁。配置、实例和端口状态写入后同步并原子替换。工作盘同步写入（默认 write-through，可用 `disk_writeback` 关掉，见 §9）与 ext4 journal 降低损坏风险，不能保证强杀时未落盘数据仍存在。

磁盘备份、恢复、重置和稀疏 TRIM 保持独立。文件浏览、编辑和复制不在磁盘模块中实现，全部交给原生 SSH/SFTP。

## 9. 执行模型与性能

**一个来宾 hart 就是一条宿主线程**：librvvm 在启动机器（以及复位后重新 spawn）时为每个 hart 建一条线程
（`src/cpu/riscv_hart.c` 里的 `thread_create(riscv_hart_run_thread, vm)`），指令翻译由 rvJIT 完成。
所以 `--cpus 4` 是真并行——四条真实线程由宿主调度器放到真实核上（我们不绑核，也不预留亲和性）。
代价是每条来宾指令都要经过翻译，单核吞吐低于原生；vCPU 数超过宿主物理核时只是互相抢时间。

两处显式的取舍开关（用法见 `docs/OPERATIONS.md` §1.2）：

- `RVVM_OPT_JIT_CACHE`（**每 vCPU** 的代码缓存，默认 32 MiB）：写满不报错、不告警，只是不再翻译新的代码块，
  之后的执行退回解释器。大项目编译正是这种负载，实测差值见 `docs/VERIFICATION.md`。
- `agent_disk_init` 里的 `RVVM_BLK_SYNC`：默认开启，即 write-through（来宾确认写入 = 宿主已经拿到）。
  `disk_writeback` 换的是宿主页缓存吸收写入；正常关机路径自己 `sync`，所以两种设置的区别只在宿主被强杀时体现。
