# 供应链与第三方组件

## 固定输入

| 输入 | 提交／版本 | SHA-256 |
|---|---|---|
| RVVM 源码 tar.gz | `abb3ace2cd5a8ed7be00394212551abd630745e1` | `edcfecc27461ee1caf5058802939cdabc8d50e4d45438532631b67098509bbd4` |
| LLVM-MinGW MSVCRT | 20261117 | `4966284839f53d1f11dfbb73f0c30f8a390e6114355b727d858043c1232b649c` |
| Alpine minirootfs | 3.24.4 riscv64 | `010683db6c73b3ad1c334fc8f93f64ae748ef67ae6d69e964929aeaf8517bff3` |
| Linux 源码 tar.xz | 6.18.62 | `490a7aedf1b355c565d3a6c05333ccccb5da82064eca46b590448a7099d7d651` |
| 原型 fw_payload.bin | 上游 2026.01 推荐文件 | `8699fda87c2f7dd56f8e1261219b4889c5ee699906a76f5c82414685c6471d02` |

Rust 标准库构建依赖来自固定 rust-src。模板使用受控 Alpine 仓库快照和 `image/agent-dev-packages.txt` 包名清单，实际安装版本写入镜像 `/etc/agent-packages.txt`；需要审计时将该清单导出并随模板归档。
包名有效性由 `image/check-packages.py` 校验：它下载 Alpine `v3.24` riscv64 的 main+community 索引，逐个解析清单（Alpine 的 clang/LLVM/PHP/Java 包名带版本号，写错要拖到在 riscv64 构建来宾里 `apk add` 才暴露）。
部署机没有网络，所以清单必须自足：只在构建期取包，运行期不做任何网络安装或更新。`AGENT_APK_OFFLINE_CACHE=1` 时额外把已安装包的 `.apk` 与本地索引存入 `/opt/agent-apk-cache`，提供离线 `apk fix`／误删修复能力（修复覆盖，不是离线安装新包）。

## 已移除组件

0.2.0 不再构建或链接 libssh2、mbedTLS，不再有 RVVM fail-closed TAP 补丁。SSH 服务由来宾 Alpine OpenSSH 包提供，宿主管理面不链接密码库。

## 发布义务

项目自有代码为 GPL-3.0-only；RVVM 库为 MPL-2.0。LLVM-MinGW、Rust、Linux、OpenSBI、U-Boot、Alpine/OpenSSH 保留各自许可证。分发 exe、固件或模板时附带 `LICENSE`、`THIRD_PARTY_NOTICES.md`、构建脚本及满足适用许可证要求的对应源码获取方式。

仓库不包含用户私钥、密码哈希、工作盘或真实主机密钥。原型固件用于复现验证；正式发布应从固定 OpenSBI/U-Boot 源码重建并归档对应源码。
