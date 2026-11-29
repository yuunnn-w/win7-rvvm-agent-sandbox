# 镜像构建

1. 在可联网的 riscv64 构建来宾中使用 `provision-agent-dev.sh` 和 `agent-dev-packages.txt` 安装 Alpine 包。仓库快照由构建者控制；实际完整版本写入 `/etc/agent-packages.txt`。
2. 正常关机并取出 rootfs，在构建机运行 `build-template.sh`。它安装 OpenSSH、原生 SFTP 和轻量控制代理，配置可选公钥／密码哈希，删除历史主机密钥，生成 raw sparse 模板。

```sh
AGENT_VM_DISK_SIZE_GIB=16 image/build-template.sh \
  ROOTFS KERNEL_IMAGE agent-template.img agent.pub root.pub root.hash agent.hash
```

除前三项外，认证参数均可省略。磁盘大小默认 8 GiB，必须为正整数。

模板不应包含用户私钥、通用公开密码或工作日志。SSH/SFTP 使用 Linux 原生账户和权限；没有 `/workspace` 或自定义文件协议限制。
