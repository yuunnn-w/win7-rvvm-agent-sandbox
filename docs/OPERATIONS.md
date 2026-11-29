# 运维手册

## 1. 运行与救援

日常运行使用 `--console file`，启动日志默认 `logs/serial.log`。需要安装或救援时使用 `--console stdio`；不要同时使用两个实例写同一工作盘。

```bat
agent-vm.exe run --disk agent-work.img --profile agent-dev --network isolated --console file
agent-vm.exe run --disk agent-work.img --network off --console stdio
```

首次没有工作盘时从只读模板创建。`--ephemeral` 创建临时副本并在退出删除，不会修改命名工作盘。

## 2. 任务

```bat
agent-vm.exe exec --key agent-id.pem --cwd /workspace/project --timeout 600 --output-limit-kib 4096 -- cmake --build build
agent-vm.exe task-start --key agent-id.pem --task-id long-build --cwd /workspace/project -- ninja
agent-vm.exe task-status --key agent-id.pem --task-id long-build
agent-vm.exe task-wait --key agent-id.pem --task-id long-build
agent-vm.exe task-cancel --key agent-id.pem --task-id long-build
```

任务退出码原样作为 CLI 退出码（限制到 0–255）。宿主超时与来宾超时不同：来宾 supervisor 负责终止进程组，宿主超时还会尝试通过新 SSH 连接取消。任务在 SSH 断开后继续，可用 ID 重查。

环境变量采用白名单。常用离线默认值包括 `GOPROXY=off`、`PIP_NO_INDEX=1`、`CARGO_NET_OFFLINE=true` 和 `NPM_CONFIG_OFFLINE=true`。

## 3. 导入导出

```bat
agent-vm.exe import --key agent-id.pem --source .\project
agent-vm.exe export --key agent-id.pem --destination .\export-new
```

导入源不能含链接或特殊文件；导出目标必须不存在。导出成功后才会出现目标目录。Windows 交叉产物不能在 riscv64 来宾中直接执行，应导出到独立测试环境。

## 4. 备份、恢复与升级

先正常执行 `sync` 和 `poweroff`，再操作：

```bat
agent-vm.exe inspect --disk agent-work.img --hash
agent-vm.exe backup --disk agent-work.img --backups backups
agent-vm.exe verify --backup backups\backup-....img --sha256 EXPECTED_HEX
agent-vm.exe restore --disk agent-work.img --backup backups\backup-....img
```

恢复前的盘保存为 `pre-restore`。升级 exe／模板不覆盖旧工作盘：先导出项目，用新模板创建新盘，验证后再删除旧盘。`reset --yes` 是破坏性操作，会保存 `pre-reset`，但仍应先导出。

## 5. 动态磁盘

`inspect` 同时报告 `logical_bytes` 和 `allocated_bytes`。前者是虚拟机看到的容量，后者是宿主实际分配。在线 `discard` 在删除文件后回收整簇空间；`fstrim` 周期任务处理遗漏。部分簇、未对齐范围和宿主不支持的操作可能暂时不能完全回收，应通过同一指标验收而不是只看文件名大小。

## 6. 故障语义

- 退出码 2：命令用法；3：配置；4：I/O；5：磁盘占用；6：超时；7：RVVM 后端；8：完整性；9：未支持；10：SSH／远端协议；130：用户中断。
- 锁冲突时不要删除 `.lock` 文件；锁由 OS 管理，进程退出自动释放。
- 强制结束宿主后，下次启动应出现 ext4 journal recovery；仍须检查工作区并在必要时使用备份。
- 非 NTFS、无法分配 JIT 内存、隔离策略失败、端口占用均应在启动虚拟机前失败。
