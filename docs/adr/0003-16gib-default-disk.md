# 0003 默认工作盘 16 GiB

## 背景

工作盘是宿主上的一个 raw 稀疏文件（Windows 上 NTFS 稀疏，见
`src/platform/windows.rs` 的 `FSCTL_SET_ZERO_DATA`）。`src/settings.rs` 里的默认值决定
"双击就能用"的第一体验；容量不够时用户要手动 `create --disk-size-gib` 或走
`agent-growdisk` 的扩容路径，而这两条都不该是第一天的必修课。

## 决定

默认 16 GiB（`agent-vm.ini` 生成值、内置默认值、`image/build-template.sh` 的
`AGENT_VM_DISK_SIZE_GIB` 三处一致）。理由：

- 实测预置内容占用：工具链 rootfs 约 4.5 GiB + 离线 apk 缓存 1.7 GiB +
  Windows 交叉 chroot 约 0.6 GiB + 预置 Rust 工具链约 1.5 GiB ⇒ 约 8.5 GiB 起步。
  8 GiB 默认值连预置内容都装不下（启动门禁要求容量 ≥ 已用的 120%）。
- 稀疏文件的逻辑容量不预占实际磁盘：16 GiB 模板实际写入约等于内容大小。
- 剩余空间是给 git clone、node_modules、target/、容器镜像留的——这些才是断网开发机
  真正会填满磁盘的东西。

## 被否决的方案与代价

- **32 GiB 更宽松**：没有实质代价（仍是稀疏），但把"用多少占多少"的错觉放大了，
  而且 `backup`/`restore` 的窗口按逻辑容量估算，容易让人误判耗时。16 GiB 不够时
  `create --disk-size-gib` 与来宾内自动 `resize2fs` 已经打通并实测过 16→24 GiB。
- **4 GiB 精简**：省的是虚拟数字，不是真实字节，却会立刻撞上门禁。

## 验证方式

`test/run-cli-checks.sh` 断言默认值与拒绝路径；启动门禁的 120% 计算见
`docs/VERIFICATION.md` 的容量一节。
