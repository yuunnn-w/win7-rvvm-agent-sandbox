# 供应链与第三方组件

## 固定指纹

| 输入 | 提交／版本 | SHA-256 |
|---|---|---|
| RVVM 源码 tar.gz | `abb3ace2cd5a8ed7be00394212551abd630745e1` | `edcfecc27461ee1caf5058802939cdabc8d50e4d45438532631b67098509bbd4` |
| libssh2 源码 tar.gz | `dd1546700d0ed8ff7138bc1ccc288286fb3ab2b4` | `67d20d434055faef76439c6829ab253c892fcdd68d9a9c86cf5824bd8366e6eb` |
| mbedTLS 官方 tar.bz2 | 3.6.8 | `bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b` |
| LLVM-MinGW MSVCRT | 20261117 | `4966284839f53d1f11dfbb73f0c30f8a390e6114355b727d858043c1232b649c` |
| Alpine minirootfs | 3.24.4 riscv64 | `010683db6c73b3ad1c334fc8f93f64ae748ef67ae6d69e964929aeaf8517bff3` |
| Linux 源码 tar.xz | 6.18.62 | `490a7aedf1b355c565d3a6c05333ccccb5da82064eca46b590448a7099d7d651` |
| 原型 fw_payload.bin | 上游 2026.01 推荐文件 | `8699fda87c2f7dd56f8e1261219b4889c5ee699906a76f5c82414685c6471d02` |

`Cargo.lock` 与 Alpine 锁文件纳入版本管理。Rust 标准库构建依赖来自固定 rust-src；首次缓存和正式离线构建应作为两个明确阶段。任何依赖升级都要求新 MR、完整测试、PE 导入扫描和许可证复审。

## 本地补丁

`patches/rvvm/0001-fail-closed-egress-policy.patch` 只修改 RVVM 的 MPL-2.0 TAP 文件，提供默认拒绝出站和状态化宿主端口转发。补丁绑定上述 RVVM 提交，不允许应用到其他提交后仍宣称同一构建指纹。

## 发布义务

项目自有代码为 GPL-3.0-only。RVVM 库与补丁文件为 MPL-2.0；libssh2 为 BSD-3-Clause；mbedTLS 使用 Apache-2.0（发行包亦可能包含其他兼容许可组件）；Linux、U-Boot 和 Alpine 包具有各自 copyleft 与来源义务。分发 exe、固件或模板时，必须附带 `LICENSE`、`THIRD_PARTY_NOTICES.md`、构建脚本、补丁和可获取对应完整源码的方式。

当前仓库不包含黄金模板、私有密钥、密码哈希、工作盘或预编译第三方二进制。原型固件仅用于复现验证；正式发布应从固定 OpenSBI／U-Boot 源码自行构建并记录其完整许可证与对应源码包。
