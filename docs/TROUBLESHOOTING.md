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

## 磁盘

`inspect` 区分逻辑容量和实际分配。删除来宾文件后执行 `fstrim -v /`，宿主 `allocated_bytes` 应下降。异常关机后先检查 ext4 journal recovery，再用标准 SFTP 抢救文件；必要时停机恢复已校验备份。
