# 发布流程

## 门槛

至少完成 core 与全特性测试、最终 bin 链接、真实 TCP/UDP 代理、PE 导入扫描和 Wine 启动/`--version`。真实 Win7 未通过时只能发布开发版或预发布。

预发布（0.3.0 就是这样）要求本地跑过真实 Windows 上的端到端矩阵：`test/run-all.sh`
（CLI 契约矩阵、创建→启动→端口发布→root SSH→预置工具链→来宾服务发布→优雅关机、
交叉编译与 `win7-check` 审计、discard/reboot/backup→restore、连续启停）。输出与结论写进
`docs/VERIFICATION.md`，发布物里带这份报告。

稳定版还需：真实 Win7 SP1 的交互（双击控制台、关机耗时、强杀恢复）、长时间运行、
异常恢复、网络服务重启与端口冲突矩阵、多实例并发压力。

## 发布步骤

1. 更新 `Cargo.toml`、CHANGELOG、供应链文档和验证报告。
2. 提交并确认工作区干净，推送 `main` 后等待 CI 全绿。
3. 给该提交打 `v<版本>` 的附注标签并推送；然后手动运行 `release.yml`（推送 main 不会自动发布）。
4. 工作流构建 PE、跑 Wine 冒烟与导入静态检查、打包源码归档 + `VERIFICATION.md` + `SHA256SUMS`，创建 **pre-release**。
5. 相同 tag 已存在时工作流的所有步骤跳过；需要新产物必须提升版本或删掉旧 release 重来。
6. 下载资产，`sha256sum -c SHA256SUMS` 必须全部 OK。

模板包含用户自己的认证配置（root 公钥、可选密码哈希），由用户在可信环境构建；
发布物里没有维护者的私钥，也不发布模板本身。
