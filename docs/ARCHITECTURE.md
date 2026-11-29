# 架构设计

## 1. 目标与不变量

系统向离线 Agent 提供真实 riscv64 Linux 工作区，而不是模拟 x86_64。以下不变量不能因新功能被绕过：

1. 默认仅 `127.0.0.1` SSH；`isolated` 策略安装失败必须拒绝启动。
2. 运行时只有一个可写虚拟盘；不隐式共享宿主目录，不执行宿主命令。
3. 工作盘写路径使用排他锁和 RVVM 排他打开；备份／恢复只在停止后执行。
4. 正式模式由 U-Boot 从盘内读取内核，不调用直接内核加载 API。
5. 所有外部输入有大小、时间和路径上限；失败不静默降级。
6. 实际验证报告必须区分 Linux、Wine、真实 Win7 和未测试。

## 2. 模块与依赖方向

```text
src/main.rs
  └── cli.rs                 参数、帮助、退出码，不含业务实现
      ├── config.rs          Profile、网络、端点和跨命令校验
      ├── disk.rs            模板、稀疏复制、备份、恢复、重置
      ├── engine/            虚拟机生命周期接口
      │   └── rvvm.rs        唯一 RVVM Rust FFI 生命周期所有者
      ├── task/              任务规范、输出上限、连接配置
      │   └── ssh.rs         静态 libssh2、通道、流式传输
      ├── transfer/          确定性 USTAR/PAX 与安全落地
      ├── platform/          文件锁、NTFS、稀疏区段、宿主预检
      ├── hash.rs            无依赖 SHA-256 与常量时间比较
      └── error.rs           稳定错误分类与进程退出码

csrc/rvvm_shim.c             static inline、设备所有权、串口日志、TAP 策略
patches/rvvm/                绑定固定 RVVM 提交的可审查 MPL 补丁
guest/agent-task             Python 标准库任务 supervisor 与归档端点
image/                       固定内核配置和可复现镜像入口
scripts/                     获取、钉版、构建和验收自动化
```

规则：`engine`、`task` 和 `transfer` 可以依赖领域与平台接口；领域模块不得反向调用 FFI。新功能先加入规范与测试，再实现适配器。CLI 不直接包含 `unsafe`。RVVM 的 C 指针由 `Machine` 独占，事件循环和取消监控线程结束后才释放。

## 3. 构建形态

- 默认 `core-only`：执行领域、磁盘、归档和任务规范测试，不包含引擎。
- `rvvm`：必须同时提供 `RVVM_DIR`、`RVVM_LIB_DIR` 和 `AGENT_VM_FIRMWARE`，缺一项即构建失败。
- `ssh`：必须提供静态 `LIBSSH2_LIB_DIR`；产品 Windows 使用 WinCNG 和 RSA-SHA2。
- `all-features` 是完整形态。CI 必须构建最终 bin，不能只链接测试目标。

项目自有 Rust 代码无 crates.io 依赖。`-Z build-std` 的依赖来自钉版 Rust 源码，其锁文件与缓存属于发布供应链，不是业务依赖。

## 4. 磁盘一致性

### 克隆

模板 → 同目录临时文件 → 稀疏区段复制 → `set_len` → `sync_all` → 原子改名。目标已存在即失败，不覆盖唯一工作盘。Linux 使用 `SEEK_DATA/SEEK_HOLE`；Windows 使用 `FSCTL_QUERY_ALLOCATED_RANGES`；不支持时才回退顺序复制。

### 备份

持有排他锁，按分配区段读取并计算完整逻辑内容 SHA-256，空洞直接进入哈希而无需读盘。镜像与 JSON 清单分别落盘。清单记录格式、逻辑大小、哈希、时间、控制面和 RVVM 版本。

### 恢复／重置

恢复先保留 `pre-restore`，替换后重新校验；重置需要 `--yes`，把当前盘改名为 `pre-reset`，模板安装失败立即回滚。临时文件名含进程和序列，不使用可预测共享目标。

### 动态回收

来宾 ext4 使用 `discard`，NVMe DSM Deallocate 进入 `rvvm_blk_trim`。Linux 宿主调用 `FALLOC_FL_PUNCH_HOLE|KEEP_SIZE`，Windows 宿主调用 NTFS 稀疏零化／回收接口。周期 `fstrim` 处理历史遗漏。逻辑容量恒定，宿主分配随写入和 TRIM 改变。

## 5. 网络状态机

```text
off       不创建 NIC/TAP。
isolated  DHCP 仅到虚拟网关；UDP/ICMP 主动流量拒绝；
          无 inbound 标记的 TCP 元组（包括来宾新 SYN）拒绝；
          仅宿主 portfwd accept 产生的会话带 inbound 标记，可继续握手和传输。
nat       显式允许用户态 NAT，同时过滤 loopback、组播等危险特殊地址。
```

策略在 TAP 绑定 NIC、启动线程之前设置。任何不支持的策略或端口绑定错误都使启动失败。

## 6. 任务生命周期

```text
validated spec → running → finished
                       ├── timeout（TERM，5 秒宽限，KILL）
                       ├── cancelled（同一进程组）
                       ├── lost（重启或 supervisor 异常退出）
                       └── failed（无法启动或 supervisor 内部错误）
```

任务目录、状态和输出持久化。stdout/stderr 分别限量并持续排空；超过上限丢弃后续内容但保留截断标记。`run` 不输出内部任务 ID；只有 `task-start` 返回 ID。密码学、进程创建和归档分别由 libssh2、Python supervisor 与 Rust 校验器负责，不手写 SSH 密码学。

## 7. 扩展规则

- 新引擎实现独立适配模块，不能改变磁盘与任务安全不变量。
- 新网络模式必须先定义状态化策略和对抗测试；禁止把 isolated 映射成 nat。
- 新归档类型必须满足同一安全落地接口，不允许直接调用宿主 `tar` 解压不可信内容。
- 新 crate／C 依赖需要 ADR、Win7 API 审计、许可证和静态构建证据。
- 新平台能力以 `support/unsupported/untested` 三态报告；未测不得写成支持。
