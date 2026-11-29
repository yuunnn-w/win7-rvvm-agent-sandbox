# 贡献指南

1. 先说明它为什么需要由项目实现，而不能直接使用 Linux、OpenSSH、SFTP 或 RVVM 原生能力。
2. 不为普通 shell、文件访问、root 权限或包管理添加项目级目录／白名单限制。
3. 网络修改要测试 loopback、wildcard、TCP、UDP、主动外连、冲突和服务重启。
4. 运行 `sh scripts/check-core.sh`、串行 Rust 测试和 `python3 tests/test_guest.py -v`。来宾集成测试需要 Linux procfs，在其他平台会跳过，因此不能只在开发机上跑 core 门禁。
5. RVVM 相关修改还需完整全特性编译和最终 bin 链接；只测 core 不够。
6. 验证报告只记录实际执行结果，区分 Linux、Wine、真实 Win7 和未测试。

`unsafe` 留在 `engine`/`platform` 并写 SAFETY 注释。C shim 只负责设备和所有权，不实现业务协议。

保留工作盘排他锁、模板不隐式覆盖和 `reset --yes`。不要用删除锁或复制正在写入的磁盘来解决并发问题。

发布必须手动触发。真实 Win7 SP1 未通过时只能标记开发版或预发布。
