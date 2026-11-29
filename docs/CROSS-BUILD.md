# 在来宾里交叉编译

来宾是 riscv64。模板里预置了三条产出路线，全部离线可用，都不增加常驻进程：

| 目标 | 工具来自 | 命令前缀 | 备注 |
|---|---|---|---|
| 本机 riscv64 Linux | 系统 `gcc`/`clang`/`rustc`/`go`/… | 无 | 默认路线，直接跑 |
| x86_64 Linux | `clang22`/`lld22` + `/opt/sysroot-x86_64-linux-{musl,gnu}` | `x86_64-linux-musl-`（默认 `-static`）、`x86_64-linux-gnu-` | musl 产物在任何 x86_64 Linux 上直接运行 |
| Windows 7 x64 | `/opt/debian-mingw` chroot 里的 mingw-w64 | `x86_64-w64-mingw32-` | 规则与理由见 `docs/WIN7-COMPAT.md` |

## 1. 先确认工具在

```sh
x86_64-linux-musl-gcc --version          # clang + Alpine x86_64 sysroot
x86_64-w64-mingw32-gcc --version         # Debian chroot，经 chroot-tool 包装
rustup toolchain list --verbose
go env GOOS GOARCH                       # Go 自带所有目标，无需额外安装
```

## 2. C / C++

```sh
cat > hello.c <<'EOF'
#include <stdio.h>
int main(void) { puts("hello"); return 0; }
EOF

# x86_64 Linux（静态，任何 glibc/musl 主机都能跑）
x86_64-linux-musl-gcc hello.c -o hello.x86_64
qemu-x86_64 ./hello.x86_64              # 在来宾里自检；拷到 x86 主机上跑是同一件事

# x86_64 Linux（glibc，动态；需要与目标系统库交互时用这个）
x86_64-linux-gnu-gcc hello.c -o hello.glibc.x86_64

# Windows 7
x86_64-w64-mingw32-gcc -D_WIN32_WINNT=0x0601 -static \
  -Wl,--subsystem,console:6.1 hello.c -o hello.exe
win7-check hello.exe                     # 导入表审计：出现 Win8+ API 就报错
```

C++ 用同一批命令的 `-g++`／`-c++` 变体（`x86_64-linux-musl-g++`、
`x86_64-w64-mingw32-g++`）。CMake：

```sh
cmake -B build-x86 -DCMAKE_TOOLCHAIN_FILE=/opt/x86_64-linux-toolchain-musl.cmake
cmake -B build-win -DCMAKE_TOOLCHAIN_FILE=/opt/mingw/toolchain-x86_64-w64-mingw32.cmake
```

## 3. Rust

`/usr/local/bin` 下的 `cargo`/`rustc` 是 rustup 包装（`RUSTUP_HOME=/opt/rustup`），
`/usr/bin` 里发行版自带的 rust 保留作后备。预置的工具链与目标记录在镜像的
`/etc/agent-rust-toolchains.txt`。

```sh
cargo build --release --target x86_64-unknown-linux-musl   # 目标 std 已预置
cargo build --release --target x86_64-pc-windows-gnu       # 链接走 chroot 的 mingw
# Win7：与 scripts/build-win7.sh 同一条路线（tier 3 目标，只能用 nightly + build-std）
cargo +nightly-2026-11-28 build --release \
  --target x86_64-win7-windows-gnu -Z build-std=std,panic_abort
```

链接器与 flags 在 `/opt/cargo/config.toml` 里配好了，不需要每条命令重复指定。

## 4. Go / JVM / 脚本

- Go 的交叉编译不需要任何额外包：`GOOS=linux GOARCH=amd64 go build`、
  `GOOS=windows GOARCH=amd64 go build`。但 Go ≥1.21 的官方 Windows 支持是 Win10+，
  产出的 exe 不保证能在 Win7 上跑。
- Java 产物（jar）与架构无关；.NET 在 riscv64 上没有可用的 SDK 包。
- 脚本类（Python/Node/Ruby/PHP/R）在来宾里运行，不做"交叉"。

## 5. chroot 的边界

`x86_64-w64-mingw32-*` 包装命令会把宿主目录以同一路径 bind 进 chroot
（`/tmp`、`/var/tmp`、`/root`、`/home` 由 `/etc/fstab` 预置，当前工作目录由
`agent-chroot-prepare` 补）。mount 需要 root：默认的 root SSH 会话直接可用；
非 root 用户请用项目目录下的默认位置，或先由 root 执行一次 `agent-chroot-prepare`。
要 apt/deb 生态就 `agent-cross` 进 chroot，里面的路径同样可见。

## 6. 明确没有的东西

- 32 位 Windows/i386 目标：没有用户场景，不在默认模板里；需要时
  `MINGW_I686=1 image/build-mingw-chroot.sh ...` 重建。
- 嵌入式/裸机（arm-none-eabi、riscv-elf、avr、sdcc）：同上，明确不做。
- wine：不能在 riscv64 来宾里运行 x86 Windows 程序的实用路径。
- 运行期安装任何包：机器是断网的。
