# ADR 0001：使用静态 libssh2＋mbedTLS

状态：已接受（2026-11-29）

原方案要求 Rust std-only，但 Win7 没有可直接假设存在的 SSH 客户端。调用 `ssh.exe` 违反零外部运行时，自写密码学不可接受。WinCNG 原型又遇到 ECDSA 的 Win10 选项、Wine DH 缺陷和算法协商限制。

决定：使用固定上游提交的 libssh2 和官方 mbedTLS 3.6.8，全部静态链接。Win7 基线为 RSA 主机密钥、RSA-SHA2、DH16/DH14 与 PEM 私钥。密码学不进入项目自有代码。`AGENT_VM_SSH_TRACE` 仅启用 KEX／认证／错误／socket 日志，不开启负载跟踪；正式库关闭 debug logging。

后果：增加 C 依赖、SBOM 和构建审查工作，但保留单 exe 和无安装运行时。上游升级必须重新评估安全修复、PE 导入和 Wine／真实 Win7 验收。
