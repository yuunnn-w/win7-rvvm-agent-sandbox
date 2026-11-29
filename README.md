# win7-rvvm-agent-sandbox

在 Windows 7 SP1 x64 上，以单个静态 `agent-vm.exe` 启动持久化的 riscv64 Alpine Linux，为离线 Agent 提供真实开发、编译、调试和产物导出环境。无需硬件虚拟化、内核驱动、第三方运行时或宿主目录共享。

> 当前为 **0.1.0 工程验收版**。Linux／Wine 的实测结果见 `docs/VERIFICATION.md`。Wine 不是 Win7；真实、干净、断网的 Win7 SP1 x64 验收仍是正式发布门禁。

## 核心能力

- Rust 控制面＋薄 C 适配层＋静态 librvvm/RVJIT；OpenSBI＋U-Boot 从盘内 extlinux 加载 Linux，无直接内核旁路。
- 单个 raw sparse NVMe 工作盘；模板克隆、排他锁、原子备份／恢复、显式重置、临时工作盘。
- **写入按需增长，删除后在线 TRIM 回收**；Linux 使用 hole punching，Windows 使用 NTFS 稀疏回收，另有周期性 `fstrim`。
- `off`／`isolated`／`nat` 三模式。默认 `isolated` 在宿主用户态失败封闭，仅允许 DHCP 和宿主端口转发建立的 TCP 会话。
- 静态 libssh2，无 `ssh.exe` 依赖；普通 `agent` 用户密钥登录、主机密钥 SHA-256 固定、独立 root 所有者入口。
- 结构化任务、stdin、工作目录、环境白名单、超时、进程组取消、输出限量、断线后状态重查。
- 流式项目导入／导出，限制条目和大小，拒绝路径穿越、链接、特殊文件及 Windows 危险名称。

## 构建

核心测试不需要 RVVM 或 SSH 库：

```sh
cargo test --no-default-features
```

完整 Windows 构建使用钉版 nightly、LLVM-MinGW MSVCRT、RVVM，以及静态 libssh2＋mbedTLS。详细步骤与哈希见 `docs/BUILD.md` 和 `docs/SUPPLY_CHAIN.md`：

```sh
scripts/build-rvvm.sh linux
scripts/build-linux.sh /path/to/fw_payload.bin
scripts/build-win7.sh /path/to/fw_payload.bin
```

## 使用示例

```bat
agent-vm.exe run --template agent-template.img --disk agent-work.img --profile agent-dev --network isolated --ssh 127.0.0.1:2222 --console file
```

首次使用密钥前，通过串口核对主机密钥，再显式信任：

```bat
agent-vm.exe health --key agent-id.pem --host-key-file agent-work.ssh-host-key --trust-on-first-use
agent-vm.exe import --key agent-id.pem --source .\my-project
agent-vm.exe exec --key agent-id.pem --cwd /workspace/my-project -- cmake -S . -B build
agent-vm.exe export --key agent-id.pem --destination .\verified-export
```

备份与恢复只能在虚拟机停止时进行：

```bat
agent-vm.exe backup --disk agent-work.img
agent-vm.exe restore --disk agent-work.img --backup backups\backup-....img
agent-vm.exe reset --template agent-template.img --disk agent-work.img --yes
```

`reset` 会保留原盘为 `pre-reset` 文件，但仍应先导出项目。更多操作见 `docs/OPERATIONS.md`。

## 文档

- `docs/ARCHITECTURE.md`：分层、所有权、状态机与扩展规则
- `docs/SECURITY.md`：威胁模型、网络与凭据边界
- `docs/BUILD.md`：可复现构建与交叉编译
- `docs/OPERATIONS.md`：运行、任务、备份和恢复
- `docs/DEVELOPMENT.md`：模块、协议、扩展步骤与审查清单
- `docs/TROUBLESHOOTING.md`：构建、启动、SSH、任务和磁盘故障
- `docs/VERIFICATION.md`：真实验证证据与未完成门禁
- `docs/SUPPLY_CHAIN.md`：钉版、哈希、SBOM 与第三方义务
- `docs/RELEASE.md`：版本、产物、发布与回滚流程
- `docs/adr/`：重要方案变更的决策记录

## 安全边界

本项目用于隔离普通开发、误删除、失控构建和网络误访问，**不用于分析专门攻击 RVVM 设备模型或 JIT 的敌意样本**。来宾 root 不等于宿主管理员，但来宾内资源限制对 root 不构成安全边界。不要在 Win7 宿主直接运行 Agent 生成的不可信 PE。

## 许可证

项目自有代码采用 **GPL-3.0-only**，见 `LICENSE`。RVVM 库、固件、Linux、Alpine、libssh2、LLVM-MinGW 等保留各自许可证；分发二进制或模板时必须同时满足对应源码与许可证义务，详见 `THIRD_PARTY_NOTICES.md`。
