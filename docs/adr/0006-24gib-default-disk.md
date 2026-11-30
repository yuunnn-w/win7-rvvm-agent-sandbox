# 0006 默认工作盘 24 GiB（取代 0003）

## 背景

0003 把默认容量从 8 GiB 提到 16 GiB，并写下触发条件："预置内容再涨到超过 13 GiB 时，
应当重新审视这个默认值而不是让用户手动扩容。" 本轮（0.4.0）就是那次触发：

- `image/agent-dev-packages.txt` 从 248 条扩到 405 条，解析后从 1340 个包到 **2009 个包**；
- Node 的两层（全局 CLI + 53 个前端库的离线 npm 缓存）再加约 0.5 GB；
- 实测同一条流水线：打包出的 16 GiB 模板 `guest_fs_used_bytes` = **11.90 GiB**（0.3.1 是 11.10 GiB），
  而工作盘首次启动还要按 `AGENT_SWAP_MIB` 建一个 2 GiB 的 swapfile → 已用约 **13.9 GiB**。

启动门禁（`src/capacity.rs`）要求配置容量 ≥ 已用字节的 120%：13.9 × 1.2 = **16.7 GiB > 16 GiB**。
也就是说 16 GiB 不再是"偏小"，而是**这张镜像根本开不起来**——`create` 之后 `start` 直接 rc=3 拒绝。

## 决定

默认 **24 GiB**，三处保持一致：`src/settings.rs` 的内置默认值与生成的 `agent-vm.ini`、
`image/build-template.sh` 的 `AGENT_VM_DISK_SIZE_GIB`、以及文档里的默认值描述。理由：

- 120% 门禁在 24 GiB 下通过（16.7 GiB ≤ 24 GiB），并留下约 **8 GiB** 真实工作区——
  这正是 0003 的出发点：git clone、`node_modules`、`target/` 才是断网开发机真正会填满磁盘的东西，
  本轮新增的前端离线安装能力就是为了让 `npm install` 能在本地发生。
- 逻辑容量不预占实际磁盘：NTFS 稀疏文件按写入量占用（`src/platform/windows.rs` 的
  `FSCTL_SET_ZERO_DATA`），24 GiB 模板的实际字节与 16 GiB 版本相同（只由预置内容决定）。
- `create`、`backup`、`--ephemeral` 的耗时按**实际写入量**走（`disk::copy_new_sparse`），
  逻辑变大不改变这些路径的实测时间；`inspect --disk` 同时报告 `logical_bytes` 与 `allocated_bytes`。

## 被否决的方案与代价

- **保持 16 GiB，砍掉离线 apk 缓存（约 2.2 GB）**：能塞回去，但代价是丢掉 `apk fix` 的离线修复能力，
  而那是这台断网机器唯一的自愈手段。用功能换容量不是正确方向。
- **20 GiB**：16.7 GiB 的门禁能过，但只留约 3.3 GiB 工作区；一个中型前端项目的 `node_modules`
  实测就有 0.5 GB 量级，一次 `cargo build` 的 target/ 也不止这个数。
- **让用户自己 `create --disk-size-gib 24`**：0003 已经说过这不该是第一天的必修课；
  而且默认值小于模板的 raw 尺寸时 `validate_capacity` 会直接拒绝启动，用户必须先读懂一条
  配置错误才能开始工作。
- **删掉预置包里最不划算的部分**：本轮逐项量过（`docs/VERIFICATION.md` 的规模一节），
  增量的大头是 Python/Rust/Go 的**工具二进制**与 `-pyc` 伴生包，它们直接决定断网下能不能干活。

## 兼容性

已有的 16 GiB 工作盘不受影响：默认值只用于新建盘；旧盘按自己的 raw 尺寸通过门禁
（它的已用量本来就 ≤ 11.9 GiB）。想升上去用 `agent-vm run --disk-size-gib 24`（只扩不缩，
来宾内 `agent-growdisk` 用 sgdisk/growpart/resize2fs 消费），实测路径见 0003 的同类描述。

## 验证方式

`test/run-cli-checks.sh` 断言：无参数首启写出的 ini 里 `disk_size_gib = 24`；
`create` 出的工作盘 `logical_bytes = 24 GiB`；小于 raw/已用 120% 的容量被拒绝（rc=3）。
`docs/VERIFICATION.md` 记录新模板的 `guest_fs_used_bytes` 与 120% 计算。
