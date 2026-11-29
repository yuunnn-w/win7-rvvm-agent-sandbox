# 故障排查

## 构建失败

### `rvvm feature requires ...`

完整引擎需要 `RVVM_DIR`、`RVVM_LIB_DIR`、`AGENT_VM_FIRMWARE`。使用 `scripts/build-rvvm.sh`，不要传入空固件绕过。

### 静态库符号无法解析

确认 RVVM 使用 `USE_LTO=0`，归档工具与编译器匹配。修改库后构建脚本会按时间戳重链；不要制造空 `libgcc.a`。

### crates.io 依赖

项目业务无 crates 依赖；若日志来自 `build-std`，属于固定 rust-src 的标准库依赖。先准备受控缓存，再离线构建，不要替换 Win7 target。

## 启动失败

### 磁盘被占用

退出码 5 表示排他锁冲突。确认另一个 `run` 是否仍在使用同一盘；不要删除锁文件。锁在进程结束时由 OS 释放。

### 非 NTFS／无法稀疏化

Win7 工作目录必须在 NTFS。检查目录写权限、宿主剩余空间和卷支持。不要把工作盘放在 FAT32。

### JIT 内存错误

宿主预检会申请一页 RW 并切换 RX。若安全软件阻止，应查看其日志并做受控例外，而不是关闭所有缓解措施。

### 网络初始化失败

`isolated` 不允许回退到 NAT。检查 SSH 端口是否被占用、监听地址是否为本机，以及 RVVM 补丁是否匹配固定提交。

## SSH 失败

### `Connection refused` 或 banner 超时

先查看串口日志，确认 DHCP、首启密钥和 sshd 已完成。首次密钥生成可能需要额外时间。健康检查是真实命令，不是只看 TCP 端口。

### 主机密钥不匹配

这是安全保护。通过串口核对当前公钥指纹、确认是否重建了模板或克隆，再显式更新信任文件。不要自动接受变化。

### 私钥无效

Win7 基线使用 RSA PEM：`ssh-keygen -t rsa -b 3072 -m PEM -f agent-id.pem`。Unix 私钥权限为 600。密码登录默认关闭，不要为排错而打开共享密码。

### 算法协商失败

当前验收基线为 RSA-SHA2＋DH16/DH14。Curve25519 需独立测试后才能启用。`AGENT_VM_SSH_TRACE=1` 可用于诊断构建的算法日志，不要在生产中公开分享认证日志。

## 任务异常

- `finished`＋非零退出码：用户命令本身失败，查看分离的 stderr；
- `timeout`：supervisor 已终止进程组；增大经过测量的 `--timeout`，不要无限等待；
- `cancelled`：所有者主动取消；
- `lost`：来宾重启或 supervisor 未写最终状态，应检查工作区和串口日志；
- 输出截断：提高 `--output-limit-kib`，或把构建日志写入来宾文件后按需导出。

## 磁盘空间

使用 `inspect` 区分逻辑容量与实际分配。写入应增加 `allocated_bytes`；删除＋TRIM 后应下降。若未下降，检查 ext4 `discard`、NVMe 支持和宿主稀疏文件系统。可在来宾执行 `fstrim -v /`，再读取宿主指标。真实 NTFS 结果不能由 Linux 结果替代。

## 崩溃恢复

异常结束宿主后，下次 ext4 应进行 journal recovery。先导出工作区，再检查文件系统；必要时停止虚拟机并从已校验备份恢复。不要复制正在写入的工作盘。
