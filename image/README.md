# 镜像构建

镜像构建分为两个明确阶段：

1. 在可联网、可控的 riscv64 构建来宾中，用 `provision-agent-dev.sh` 和 `alpine-3.24.4-packages.lock` 安装精确版本。缺少锁定版本必须失败，不自动升级。生成的 rootfs 不得包含任何用户私钥。
2. 正常关机并取出 rootfs，在构建机运行 `build-template.sh`。脚本安装当前 `guest/` 配置、创建账户、应用所有者公钥与哈希、删除主机密钥、固定文件系统标识、启用在线 discard 并生成 8 GiB raw sparse 模板。

不要在正式模板中放入测试私钥、通用 root 密码、任务日志或工作区文件。当前默认串口为本地所有者 root 控制台，密码哈希仅用于自行切换 getty 的定制。

`linux-6.18.62.fragment` 是实际启动配置的维护源；`scripts/build-kernel.sh` 会生成完整配置和内核。模板构建的位级可复现性取决于钉住 e2fsprogs、内核构建时间戳和所有输入；首次发布必须对两次独立构建做 SHA-256 对照。
