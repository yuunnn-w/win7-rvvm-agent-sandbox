# 第三方许可证与来源通知

各组件保留原许可证，组合分发时满足所有适用义务。

| 组件 | 来源 | 主要许可 |
|---|---|---|
| RVVM 库及设备实现 | https://github.com/LekKit/RVVM （固定提交见供应链文档） | 库 MPL-2.0；参考 CLI GPL，不纳入本项目 |
| LLVM-MinGW／MinGW-w64／compiler-rt／libunwind | https://github.com/mstorsjo/llvm-mingw 20261215 | 各项目原有许可 |
| Rust 标准库源码 | https://www.rust-lang.org/ 钉版 nightly | MIT 或 Apache-2.0 |
| Linux 内核 | https://www.kernel.org/ 6.18.68 | GPL-2.0-only（含内核自身说明） |
| OpenSBI | https://github.com/riscv-software-src/opensbi | BSD-3-Clause |
| U-Boot | https://github.com/u-boot/u-boot | GPL-2.0-or-later 及组件许可 |
| Alpine／OpenSSH 软件包 | https://alpinelinux.org/ 3.25.1 | 逐包许可，见包元数据与 SBOM |

宿主不再链接 libssh2 或 mbedTLS。RVVM 使用固定上游用户态 NAT，无本地 MPL 网络补丁；只有一处本地修改：
`scripts/build-rvvm.sh` 修正 `src/util/utils.h` 的 UTF-8 解码掩码（3/4 字节序列的续字节 `0x1F`→`0x3F`，否则中文路径打不开），详见 `docs/SUPPLY_CHAIN.md`。

仓库包含控制面、C shim、内核配置、包名清单和镜像构建脚本。发布 exe／固件／模板时，应提供满足适用许可证要求的对应源码、固定工具链信息和许可证全文；仅提供链接不能替代某些 GPL 组件的对应源码义务。

仓库和发布包不得包含用户私钥、密码哈希、工作盘或真实主机密钥。每个磁盘克隆首次启动生成独立 SSH 主机密钥。
