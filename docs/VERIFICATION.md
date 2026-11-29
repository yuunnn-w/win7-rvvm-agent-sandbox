# 验证报告

日期：2026-11-28 至 2026-11-29。以下是本次工作环境的实际结果，不是跨机器性能承诺。

## 自动化与静态检查

| 项目 | 结果 |
|---|---|
| `cargo fmt --check` | 通过 |
| core／all-features Clippy `-D warnings` | 通过 |
| core 单元测试 | 16 项通过 |
| RVVM＋SSH 全特性测试 | 17 项通过 |
| SHA-256 标准向量、逐字节与分块 | 通过 |
| 排他锁（同进程与跨描述符） | 通过 |
| 模板克隆、备份、恢复、重置 | 通过 |
| 8 GiB 稀疏盘克隆与分配量检查 | 通过 |
| tar 校验和、PAX、Unicode 长路径 | 通过 |
| 穿越、链接、ADS、保留名、截断攻击 | 通过 |
| 真实 OpenSSH 任务、超时、取消、重查 | 通过 |
| 主机密钥不匹配拒绝 | 通过 |

测试曾发现并修复：逐字节 SHA 状态错误、同进程 `fcntl` 锁语义错误、tar 目录尾斜杠过度拒绝、任务 stdout 混入内部 ID、取消时僵尸导致的固定等待、静态库时间戳未触发重链，以及 Windows 栈上 1 MiB 缓冲区溢出。

## 真实 Linux／RVVM

实际构建并使用以下链路启动：

```text
OpenSBI 1.6 → U-Boot 2025.01 → NVMe 分区 extlinux → Linux 6.18.62 → Alpine 3.24.4
```

来宾报告 `riscv64`，NVMe／RTL8169／DHCP／OpenRC／OpenSSH 均实际运行。标准 OpenRC 启动与专用所有者 `poweroff` 通过。

### 动态磁盘实测

| 阶段 | 宿主实际分配 |
|---|---:|
| 基线 | 94,146,560 B |
| 写入 64 MiB 随机文件 | 161,251,328 B |
| 删除文件并在线 TRIM | 94,142,464 B |

这验证了 ext4 `discard` → NVMe Deallocate → RVVM `rvtrim` → Linux hole punching。周期 `fstrim` 用于补充回收。

### 隔离网络

在 `isolated` 下，宿主 SSH 健康检查和任务成功；来宾对网关的 ICMP 与主动 TCP 连接均失败。端口转发使用内部 `inbound` 会话标记，来宾新 SYN、UDP 和 ICMP 不获得该豁免。

### 离线真实编译

在 Wine 中的 Windows PE 启动 RVVM，并通过 SSH 在隔离来宾完成：

- C 与 C++ CMake/Ninja 构建，CTest 2/2，通过线程、异常和原子操作；
- Rust 1.96.1 release 离线构建并运行；
- Go 1.26.11 原生构建并运行；
- Go `CGO_ENABLED=0 GOOS=windows GOARCH=amd64 GOAMD64=v1` 交叉生成 PE；
- Python 3.14 原生扩展编译、加载并返回预期结果。

Go Windows 首次交叉构建约 289 秒。首次 Go 原生构建在 300 秒预算下超时，使用缓存后以 1200 秒上限重试成功；这属于预算数据，不作为性能基准。

## Windows PE 与 Wine

- 目标：`x86_64-win7-windows-gnu`，钉版 nightly 自建 std；
- PE 为 CUI，子系统版本 6.0；
- 最终干净构建为 6,030,336 B（约 5.75 MiB），低于 8 MiB；SHA-256 为 `c3717f29c2deb705c4095b558554e3c261e853b41531018094a5cda20b66d218`；
- 仅导入 Win7 系统 DLL，无第三方 MinGW／密码学 DLL；
- Wine 8.0 独立 Windows 7 前缀下，版本、磁盘管理、完整 RVVM 启动和 SSH 任务通过；
- Windows SSH 使用静态 libssh2＋mbedTLS、RSA 主机密钥、RSA-SHA2 和 PEM 私钥。

## 明确未完成／限制

1. **真实 Win7 SP1 x64 尚未执行**。当前没有合法 Win7 镜像或真实机器，因此不标记为真实 Win7 通过。
2. Curve25519 不作为当前 Win7 默认通过项；已验收基线为 DH16/DH14。后续优化需独立回归。
3. Windows 交叉生成的 Go PE 仅证明构建成功；新版 Go 的实际 Win7 运行兼容性未验证，需要合适工具链与独立 Win7 测试机。
4. 当前固件是哈希匹配的推荐预构建原型。正式固件需从固定 OpenSBI／U-Boot 源码重建并归档对应源码。
5. 50 次启动、24 小时编译、故障注入矩阵、真实 NTFS TRIM、QEMU 同镜像性能对照尚需目标环境执行。
6. 本项目不是高安全恶意样本分析沙箱。

任何正式 release 必须把上述第 1 项和目标环境相关项作为发布门禁，不能以本报告中的 Wine 结果替代。
