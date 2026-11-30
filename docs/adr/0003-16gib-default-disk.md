# 0003 默认工作盘 16 GiB

> **状态：已被 [0006](0006-24gib-default-disk.md) 取代。** 仍然成立的结论（稀疏文件不预占实际磁盘、
> 120% 门禁的算法、剩余空间是给 node_modules/target/ 留的）在 0006 里继续适用；
> 具体数字（16 GiB 与它的余量）已经过时。

## 背景

工作盘是宿主上的一个 raw 稀疏文件（Windows 上 NTFS 稀疏，见
`src/platform/windows.rs` 的 `FSCTL_SET_ZERO_DATA`）。`src/settings.rs` 里的默认值决定
"双击就能用"的第一体验；容量不够时用户要手动 `create --disk-size-gib` 或走
`agent-growdisk` 的扩容路径，而这两条都不该是第一天的必修课。

## 决定

默认 16 GiB（`agent-vm.ini` 生成值、内置默认值、`image/build-template.sh` 的
`AGENT_VM_DISK_SIZE_GIB` 三处一致）。理由：

- 实测完整预置内容的占用（0.3.0 增补后）：`guest_fs_used_bytes` = 10.3 GiB，其中
  工具链 rootfs + 离线 apk 缓存约 5.6 GiB、Windows 交叉 chroot 1.2 GiB、
  预置 Rust 工具链 2.0 GiB、x86_64 Linux 两套 sysroot 0.1 GiB。启动门禁要求容量
  ≥ 已用的 120% = 12.4 GiB，16 GiB 通过并留下约 5.7 GiB 工作区。
- 稀疏文件的逻辑容量不预占实际磁盘：16 GiB 模板在 NTFS 上实际只写入约 11 GiB。
- 剩余空间是给 git clone、node_modules、target/ 留的——这些才是断网开发机真正会填满磁盘的东西。

## 被否决的方案与代价

- **24/32 GiB 默认**：真实占用不变（仍是稀疏），但把"用多少占多少"的错觉放大，
  并且 `backup`/`restore` 的窗口按逻辑容量估算，容易让人误判耗时。需要更大工作区时
  `create --disk-size-gib 32` 与来宾内自动 `resize2fs` 已经打通（实测 16→24 GiB）。
  预置内容再涨到超过 13 GiB 时，应当重新审视这个默认值而不是让用户手动扩容。
- **4/8 GiB 精简**：省的是虚拟数字，不是真实字节，却会立刻撞上门禁。

## 验证方式

`test/run-cli-checks.sh` 断言默认值与拒绝路径；启动门禁的 120% 计算见
`docs/VERIFICATION.md` 的容量一节。
