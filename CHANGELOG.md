# 变更记录

## 0.3.0 — 2026-11-29

面向完全断网的 Win7 部署机：来宾工具链一次装全，运行期不再需要任何网络安装。

- `image/agent-dev-packages.txt` 扩到 229 条（索引计算的安装闭包约 866 包 / 1.47 GiB 下界）：C/C++/Fortran、Rust、Go、Python、Node、Ruby、PHP、Java 21+Maven+Gradle、Lua/Tcl/Perl/Pike，常用库 `-dev`，PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2（安装但不 enable），编辑器与诊断工具，以及 git-lfs/subversion/mercurial/cvs。
- 生态兼容层，全部不新增常驻进程：`gcompat`（预编译 glibc 二进制）、`podman`/`buildah`/`skopeo`/`crun`/`passt`（可 `podman load` 离线镜像）、`debootstrap`+`dpkg`（来宾内构建 Debian chroot）、`qemu` 跨架构模拟。
- 修正已在 Alpine 3.24 失效的包名：`clang`→`clang22`、`clippy`→`rust-clippy`；旧清单在 3.24 上 `apk add` 会直接失败。
- 新增 `image/check-packages.py`，core 门禁按官方 riscv64 索引解析清单，包名错误不再拖到模板构建时暴露。
- `provision-agent-dev.sh` 支持 `AGENT_APK_OFFLINE_CACHE=1`，把已装包与本地索引存进 `/opt/agent-apk-cache`，离线可 `apk fix`；`build-template.sh` 保留该本地仓库。
- `agent` 账户补 `subuid`/`subgid` 区间，rootless 容器开箱可用；删除遗留的 `/workspace` 目录，`reset` 错误提示不再提 `/workspace`。
- `image/build-template.sh` 接受已记录包清单的 rootfs，不再只认 `/etc/alpine-release`。
- 默认工作盘／模板容量 8 GiB → 16 GiB（`agent-vm.ini`、内置默认值与 `build-template.sh` 同步）。预置内容实测约 4.5 GiB，8 GiB 只剩约 3.5 GiB 工作区；容量是 raw 稀疏文件，不预占实际磁盘。
- `provision-agent-dev.sh` 的架构校验改为读取 rootfs 的 `/etc/apk/arch`，不再要求构建主机本身是 riscv64：同一份 rootfs 在真实构建来宾或 qemu-user chroot 里都能安全构建。
- core 门禁在非 Linux 主机的可运行性修复（见 ee48c74）。

默认模板 8 GiB 足够：预置内容约占 1.5–2 GiB，120% 容量门禁仍远小于 8 GiB。真实体积与首启数据见 `docs/VERIFICATION.md`。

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
