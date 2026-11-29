# 变更记录

## 未发布

- `scripts/check-core.sh` 改为探测可用的 Python 3 解释器：Windows 上 `python3` 是 Store 占位程序，只返回退出码 49。
- `tests/test_guest.py` 在缺少 Linux procfs 的主机上显式跳过并说明原因，不再表现为来宾代理断言失败；CI 仍实际执行。

## 0.2.0 — 2026-11-29

纯虚拟机架构改造，命令行不兼容 0.1.0 的 Agent 管理接口。

- 删除自定义 `exec`、`task-*`、`import/export`、`agent-task` 和 tar 文件协议。
- 日常使用原生 SSH、SFTP、SCP、Xshell、Xftp；root 使用 Linux 原生权限，无 `/workspace` 限制。
- 删除宿主 libssh2/mbedTLS、管理密钥、主机指纹和 TOFU 配置。
- 删除 `isolated` 出口封闭补丁，默认用户态 NAT 主动联网，无桥接或宿主 TAP 驱动。
- 自动发现来宾 TCP/UDP 服务，同 IPv4 地址和端口发布，包括来宾 loopback 服务。
- 宿主端口冲突只停止目标来宾服务并记录状态，VM 和其他服务继续运行。
- 新增 `start`、`stop`、`ports`，支持 `--memory-mib`、`--cpus` 和自定义模板磁盘大小。
- 新增 exe 同目录 `agent-vm.ini`，默认双核/2 GiB；无启动路径不启动，已有 disk 优先，只有 image 时自动创建并回写 disk。
- 硬件优先级为命令行 > 配置 > 内置默认值，不在工作盘写入隐藏硬件元数据；新模板使用 GPT，旧 MBR 兼容。
- 无参数 WSL 式 root SSH 控制台、已有实例直接附加、新镜像串口日志可见；关闭窗口不关闭后台 VM，支持原生 poweroff/reboot。
- 全局单实例锁、真实控制通道验证、陈旧实例恢复；强杀恢复依赖同步磁盘与 ext4 journal，不承诺未落盘数据。
- 启动前按 MBR/GPT 实际分区读取 ext4 已用块，拒绝低于 raw／文件系统大小或已用空间 120% 的配置；失败新盘自动清理。
- UDP 转发客户端映射支持主动关闭与空闲回收；Win7 配置／端口状态采用原子替换。
- 模板提供仓库内包名清单和实际版本清单，SSH 密钥／密码哈希可选。
- 修复 RVVM 静态库漏掉 `elf_load`、最终程序出现 `bin_objcopy` 未定义的问题。
- 发布工作流改为手动触发，推送 main 不自动发布未经真实 Win7 验证的产物。

## 0.1.0 — 2026-11-29

初始工程验收版：Rust 控制面、静态 RVVM、稀疏盘与 TRIM、状态化隔离网络、静态 libssh2、结构化任务和自定义导入导出。

真实 Win7 SP1、真实 NTFS TRIM 和长期稳定性仍需目标环境验收。
