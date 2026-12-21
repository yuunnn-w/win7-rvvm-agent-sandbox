# 发布流程

## 门槛

至少完成 core 与全特性测试、最终 bin 链接、真实 TCP/UDP 代理、PE 导入扫描和 Wine 启动/`--version`。真实 Win7 未通过时只能发布开发版或预发布。

`release.yml` 默认发布 **pre-release**；把它升成正式 release 需要显式传 `-f prerelease=false`（输入参数会写进
workflow 的运行记录，谁决定的可以追溯）。0.3.0 就是这样由用户决定升为正式 release 的：功能门禁全部在真实
Windows + 真实 RVVM 来宾上跑过（含来宾 `reboot`），**但真实 Win7 SP1 的交互仍未验证**——发布说明里保留这句话，
不要因为它不是 pre-release 就把它当成 Win7 支持承诺。

预发布要求本地跑过真实 Windows 上的端到端矩阵：验证脚本放在宿主机的 `test/` 目录里（**不在仓库内**，因为里面是本机路径与镜像地址；入口是运行目录里的 `chain21.sh`/`chain23.sh` 这类串行链，每阶段前有守卫）
（CLI 契约矩阵、创建→启动→端口发布→root SSH→预置工具链→来宾服务发布→优雅关机、
交叉编译与 `win7-check` 审计、`discard`/`backup→restore`、连续启停）。
**来宾 `reboot` 现在是门槛的一部分**：每条链都跑 `test/reboot-check.sh`（二次引导、`boot_id` 变化、控制通道与
SSH 自动恢复、VM 进程与锁不变、之后仍能优雅关机），`stability-check.sh` 里的复位一步要 `REBOOT=1` 才执行。
**0.3.1 起还有 `test/caps-check.sh`**：来宾必须真的能建 TUN/bridge/veth/wireguard 设备、`nftables` 与
`iptables -t nat` 的 MASQUERADE 能用、swap 在**每一次启动**（包括第二次启动同一张盘）都处于启用状态。
内核开关或镜像里的工具链改动，没有这一条就不算验证过。
输出与结论写进 `docs/VERIFICATION.md`，发布物里带这份报告。

真实 Win7 SP1 的交互（双击控制台、关机耗时、强杀恢复）从 2026-12-20 起**有过一次真实的**：用户在另一台
Windows 7 旗舰版 SP1 x64 上跑完 0.5.0 的交付包，报告收录在 `docs/field-reports/`。两条由此确定的规矩：

1. **那份验收证明的是那一个版本的交付物**。换了 `agent-vm.exe` 就要回到那台机器复测才算这一版通过真实 Win7；
   复测入口是 `test/report-checks.py`（把那份报告 §10 的判据写成了 29 项可重跑的检查）与
   `test/probe-parent-launch.py`（那台机器上出现的"被 Python 拉起时 0xC0000005 且零输出"）。
2. 没有复测就发布时，**必须把这件事写在 `docs/VERIFICATION.md` 与发布说明里**。v0.5.1 是先发布、后在 2026-12-21
   回到那台机器复测的（`docs/field-reports/2026-12-21-win7-sp1-x64-retest.md`：29 项判据与 12 项端到端全过，
   108 种启动形态没有复现那次崩溃）；§7.1 的根因仍未证实，这一条继续留在 `docs/VERIFICATION.md` 的"仍未证实的"里。

稳定版还需（这些仍未做过）：长时间运行、异常恢复、网络服务重启与端口冲突矩阵、多实例并发压力；
以及上面第 1 条——每一版在自己的机器上复测。

测量前提也写在 `test/README.md` 里，不满足就不要把数字当结论：一次只跑一个 VM、宿主的 22 端口真空着、
测空间回收要用没有 NTFS 目录压缩的目录。

## 发布步骤

1. 更新 `Cargo.toml`、CHANGELOG、供应链文档和验证报告。
2. 提交并确认工作区干净，推送 `main` 后等待 CI 全绿。
3. 给该提交打 `v<版本>` 的附注标签并推送；然后手动运行 `release.yml`（推送 main 不会自动发布）。
4. 工作流构建 PE、跑 Wine 冒烟与导入静态检查、打包源码归档 + `VERIFICATION.md` + `SHA256SUMS`，创建 **pre-release**。
5. 相同 tag 已存在时工作流的所有步骤跳过；需要新产物必须提升版本或删掉旧 release 重来。
6. 下载资产，`sha256sum -c SHA256SUMS` 必须全部 OK。

模板包含用户自己的认证配置（root 公钥、可选密码哈希），由用户在可信环境构建；
发布物里没有维护者的私钥，也不发布模板本身。
