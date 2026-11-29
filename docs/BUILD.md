# 构建指南

## 1. 核心与代理

安装 `nightly-2026-11-28` 的 rustfmt、clippy；测试代理还需要 Python 3：

```sh
sh scripts/check-core.sh
cargo test --no-default-features -- --test-threads=1
python3 tests/test_guest.py -v
```

业务代码没有 crates.io 依赖，也不链接 libssh2。

## 2. Linux 完整开发构建

```sh
scripts/build-rvvm.sh linux
scripts/build-linux.sh /absolute/path/to/fw_payload.bin
```

RVVM 源和固件哈希见 `docs/SUPPLY_CHAIN.md`。构建脚本同时生成静态与动态库目标以得到完整对象集合，并检查 `elf_load` 已进入静态归档。

## 3. Windows 7 SP1 x64

安装固定 LLVM-MinGW MSVCRT 和带 rust-src 的 nightly：

```sh
export LLVM_MINGW=/opt/llvm-mingw-20261117-msvcrt
scripts/build-rvvm.sh windows
scripts/build-win7.sh /absolute/path/to/fw_payload.bin
```

脚本使用 `x86_64-win7-windows-gnu`、`-Z build-std=std,panic_abort` 和静态 RVVM，输出 `dist/agent-vm.exe`、导入报告和 SHA-256。不再需要 libssh2、mbedTLS 或它们的环境变量。

## 4. Alpine 模板

在可联网的 riscv64 构建来宾中准备 `image/agent-dev-packages.txt`、`guest/` 文件，然后运行 `image/provision-agent-dev.sh`。`AGENT_APK_REPOSITORY` 应指向受控 Alpine 快照；安装完成后 `/etc/agent-packages.txt` 记录实际完整版本，不依赖仓库中缺失的锁文件。

将 provisioned rootfs 取出后：

```sh
AGENT_VM_DISK_SIZE_GIB=16 image/build-template.sh \
  ROOTFS KERNEL_IMAGE agent-template.img agent.pub root.pub root.hash agent.hash
```

公钥和密码哈希参数均可选。提供哈希可启用相应账户的密码认证；提供公钥可启用密钥认证。默认模板大小为 8 GiB。模板生成器使用 GPT，安装 OpenSSH、SFTP、控制代理和原生扩容工具，删除历史主机密钥，由每个克隆首次启动生成新主机密钥。工作盘只保存操作系统，不保存 CPU／内存等隐藏硬件元数据。

OpenSSH 自带 SFTP subsystem，不安装 agent 文件传输服务。

## 5. 验证边界

Linux 构建、代理集成、最终 PE 链接、Wine 和真实 Win7 是不同结论。真实 Win7 SP1 未执行时，只能报告开发版或预发布，不得声称稳定支持。
