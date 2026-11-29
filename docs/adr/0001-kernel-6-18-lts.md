# 0001 内核固定在 6.18 LTS 线，只升点版本

## 背景

来宾内核随模板分发（`/boot/Image`），部署机完全断网。它不是可以自动更新的组件：
换一次内核就要重建模板并重跑全套启动验证。同时它跑在 RVVM 模拟的 virtio-NVMe、
virtio-net、16550A 串口上，riscv64 的模拟环境比物理硬件更挑剔。

## 决定

- 跟 stable/longterm 的 **6.18** 线（kernel.org 标注 longterm，维护到 2027-12）。
  升版本只升点版本：6.18.62 → 6.18.65 这种，`scripts/build-kernel.sh` 里同时更新
  `VERSION` 与 `SHA`，`docs/SUPPLY_CHAIN.md` 同步。
- 配置用 `defconfig` + 显式开关，全部内建（`=y`），不用模块、不用 initrd。
- 显式 `--disable RISCV_ISA_V`：RVVM 的模拟不实现向量扩展，内核一旦在启动路径上
  用到 V 指令就是非法指令 trap，而不是性能下降。
- 需要的能力显式打开：`BLK_DEV_NVME`、`EXT4_FS`、`EFI_PARTITION`、`DEVTMPFS_MOUNT`、
  `R8169`/virtio、`POWER_RESET_SYSCON_POWEROFF`（优雅关机走这条）。

## 被否决的方案与代价

- **跟 mainline（7.x）**：更新的功能对这个用途没有收益，代价是每次大版本要重新验证
  RVVM 兼容性、重做 config 与启动测试；断网部署机上换内核不是"打个补丁"。
- **只用 defconfig**：省不下任何运行成本，但 `POWER_RESET_*` 与 ext4 这类必需项
  在 riscv64 defconfig 里不全是 `y`，缺一个就是启动或关机失败。
- **initrd + 模块化**：多一个构建输入和一条启动失败路径；根文件系统在同一个
  ext4 分区里，不需要 initrd。

## 验证方式

`sh scripts/build-kernel.sh` 后检查 `build/linux-<ver>/.config` 里上述开关；
真实启动看串口日志（`docs/VERIFICATION.md` 的首启/关机时间、`reboot: Power down`）。
