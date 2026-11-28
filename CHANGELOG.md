# 变更记录

## 0.1.0 — 2026-11-29

工程验收版。

- Rust 控制面、薄 C shim、静态 RVVM／RVJIT 与盘内 OpenSBI→U-Boot→Linux 启动链。
- 稀疏模板、单工作盘、排他锁、原子备份／恢复、显式重置和临时盘。
- 在线 TRIM 与周期 fstrim，实测删除后宿主分配下降。
- 状态化 `off`／`isolated`／`nat`，默认仅本机 SSH。
- 静态 libssh2＋mbedTLS，主机密钥固定、普通 Agent 和 root 所有者密钥。
- 结构化任务、超时、取消、输出限量、断线重查和安全流式导入导出。
- Win7 nightly 自建 std、LLVM-MinGW MSVCRT、PE 导入扫描和 Wine 回归。

真实 Win7 SP1、真实 NTFS TRIM、长期稳定性和正式发布门禁仍需目标环境验收，详见验证报告。
