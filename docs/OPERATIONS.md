# 操作手册

## 1. 启动与停止

首次直接运行 exe 只生成同目录 `agent-vm.ini`。填写 `[paths] image` 或 `disk` 后，无参数运行即可启动。硬件默认 2 vCPU、2048 MiB、8 GiB；命令行 `--cpus`、`--memory-mib`、`--disk-size-gib` 优先于配置。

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

配置中的 `disk_size_gib` 只确定新盘大小；已有盘必须显式传 `--disk-size-gib` 才扩容。容量若小于当前 raw 文件或文件系统逻辑容量，或小于 ext4 实际已用空间的 120%（字节级向上取整），启动前拒绝。`inspect` 输出 `guest_fs_used_bytes` 和 `guest_minimum_120_percent_bytes` 供核对。宿主只扩展 raw sparse 文件，来宾启动时由原生 `sgdisk`（GPT）、`growpart` 和 `resize2fs` 扩展分区和文件系统；不允许缩小。新盘容量验证失败会删除刚创建的半成品。

`--network off` 只用于不需要网络的前台救援。后台管理和自动端口发布需要网络开启。

## 2. WSL 式控制台

无参数启动会保留窗口。新镜像阶段持续镜像串口日志；SSH 就绪后自动打开 root 控制台。已有 VM 时直接附加，不创建第二个实例。`[ssh] user = root` 和可选 `key` 仅用于这个原生客户端，不限制 Xshell/Xftp。

关闭控制台或执行普通 `exit` 不停止后台 VM。来宾 `poweroff` 正常关机后窗口退出；`reboot` 让 RVVM 原生复位并自动重连。控制台不应被当成服务本身。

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

## 3. 任意网络服务

例如在 SSH shell 中启动：

```sh
python3 -m http.server 8831 --bind 127.0.0.1
```

随后宿主浏览器直接访问 `http://127.0.0.1:8831/`。改为 `--bind 0.0.0.0` 后，宿主监听地址也相应为 `0.0.0.0:8831`。无需修改启动参数或重启 VM。

`ports` 每行依次显示：协议、来宾地址、宿主地址、状态和可选错误。宿主地址冲突时只停止对应来宾服务，VM 不会退出。

## 4. 控制台

`--console file` 把启动和代理诊断写入 `logs/serial.log`。`--console stdio` 用于前台安装和救援。`--console-log-limit-mib 0` 表示不限制日志大小，默认 16 MiB。

## 5. 磁盘

```bat
agent-vm.exe inspect --disk agent-work.img --hash
agent-vm.exe backup --disk agent-work.img --backups backups
agent-vm.exe verify --backup backups\backup-....img --sha256 EXPECTED_HEX
agent-vm.exe restore --disk agent-work.img --backup backups\backup-....img
agent-vm.exe reset --template agent-template.img --disk agent-work.img --yes
```

先正常停止 VM 再操作。恢复保留 `pre-restore`，重置保留 `pre-reset`。`--ephemeral` 创建临时副本并在退出删除。

日常文件迁移应使用 Xftp/SFTP，不要再从正在写入的虚拟盘中手工复制文件系统映像。

## 6. 退出码

2：用法；3：配置；4：I/O；5：磁盘占用；6：超时；7：RVVM 后端；8：完整性；9：未支持；10：来宾控制协议；130：用户中断。
