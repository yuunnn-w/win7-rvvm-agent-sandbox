# 第三方许可证与来源通知

本项目不将第三方组件重新声明为 GPL。各组件保留原许可证；组合分发时同时满足所有适用义务。

| 组件 | 来源 | 主要许可 |
|---|---|---|
| RVVM 库及设备实现 | https://github.com/LekKit/RVVM （固定提交见供应链文档） | 库 MPL-2.0；参考 CLI GPL，不纳入本项目 |
| RVVM TAP 本地补丁 | 本项目 `patches/rvvm/` | 对修改文件保留 MPL-2.0 |
| libssh2 | https://github.com/libssh2/libssh2 （固定提交） | BSD-3-Clause |
| mbedTLS | https://github.com/Mbed-TLS/mbedtls 3.6.8 官方包 | Apache-2.0；第三方子组件见其许可证 |
| LLVM-MinGW／MinGW-w64／compiler-rt／libunwind | https://github.com/mstorsjo/llvm-mingw 20261117 | 各项目原有许可 |
| Rust 标准库源码 | https://www.rust-lang.org/ 钉版 nightly | MIT 或 Apache-2.0 |
| Linux 内核 | https://www.kernel.org/ 6.18.62 | GPL-2.0-only（含内核自身说明） |
| OpenSBI | https://github.com/riscv-software-src/opensbi | BSD-3-Clause |
| U-Boot | https://github.com/u-boot/u-boot | GPL-2.0-or-later 及组件许可 |
| Alpine 软件包 | https://alpinelinux.org/ 3.24.4 | 逐包许可，见包元数据与 SBOM |

## 对应源码

仓库包含控制面、C shim、所有本地补丁、内核配置、包锁和镜像构建脚本。发布 exe／固件／模板时，应同时提供或长期托管对应源码压缩包、固定工具链信息和第三方许可证全文。仅提供 GitHub 链接不能替代 GPL 组件在二进制分发时适用的对应源码义务。

## 隐私与密钥

仓库和发布包不得包含用户私钥、密码哈希、工作盘、项目导出、真实主机密钥或日志。模板在构建时删除全部 SSH 主机密钥，由每个克隆首次启动独立生成。
