# ADR 0003：稀疏增长与自动 TRIM 回收

状态：已接受（2026-11-29）

用户要求逻辑容量固定、宿主按写入增长、删除后自动缩小。仅使用 sparse copy 不足以回收已有块。

决定：raw sparse NVMe 盘＋ext4 在线 `discard`＋周期 `fstrim`。RVVM NVMe DSM 调用宿主 `rvtrim`；Linux 使用 hole punching，Windows 使用 NTFS 稀疏回收。复制优先使用宿主分配区段，克隆不计算完整逻辑哈希；备份仍计算完整逻辑 SHA-256。零哈希缓冲区为静态只读，避免 Win7 栈溢出。

后果：删除后的回收受簇对齐和宿主能力影响，用 `logical_bytes` 与 `allocated_bytes` 分别观测。没有在线 COW 或 VHDX 快照语义。
