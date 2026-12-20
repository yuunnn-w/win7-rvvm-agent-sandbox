# 在来宾里交叉编译

来宾是 riscv64。模板里预置了三条产出路线，全部离线可用，都不增加常驻进程：

| 目标 | 工具来自 | 命令前缀 | 备注 |
|---|---|---|---|
| 本机 riscv64 Linux | 系统 `gcc`/`clang`/`rustc`/`go`/… | 无 | 默认路线，直接跑 |
| x86_64 Linux | `clang23`/`lld23` + `/opt/sysroot-x86_64-linux-gnu`（Debian 的 `*-amd64-cross` 运行时） | `x86_64-linux-gnu-`（默认 `-static`） | 实测产物直接在任何 x86_64 Linux 上运行 |
| Windows 7 x64 | `/opt/debian-mingw` chroot 里的 mingw-w64 | `x86_64-w64-mingw32-` | 规则与理由见 `docs/WIN7-COMPAT.md` |

## 1. 先确认工具在

```sh
x86_64-linux-gnu-gcc --version         # clang + Debian amd64-cross sysroot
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

# x86_64 Linux（默认 -static：产物在任何 x86_64 Linux 上直接运行，没有 glibc 版本问题）
x86_64-linux-gnu-gcc hello.c -o hello.x86_64
qemu-x86_64 ./hello.x86_64              # 在来宾里自检；拷到 x86 主机上跑是同一件事
x86_64-linux-gnu-g++ hello.cc -o helloxx.x86_64   # C++ 用 libstdc++（来自同一套 cross 包）

# Windows 7
x86_64-w64-mingw32-gcc -D_WIN32_WINNT=0x0601 -static \
  -Wl,--subsystem,console:6.1 hello.c -o hello.exe
win7-check hello.exe                     # 导入表审计：出现 Win8+ API 就报错
```

C++ 用同一批命令的 `-g++`／`-c++` 变体（`x86_64-linux-musl-g++`、
`x86_64-w64-mingw32-g++`）。CMake：

```sh
cmake -B build-x86 -DCMAKE_TOOLCHAIN_FILE=/opt/x86_64-linux-toolchain-gnu.cmake
cmake -B build-win -DCMAKE_TOOLCHAIN_FILE=/opt/mingw/toolchain-x86_64-w64-mingw32.cmake
```

## 3. Rust

`/usr/local/bin` 下的 `cargo`/`rustc` 是 rustup 包装（`RUSTUP_HOME=/opt/rustup`），
`/usr/bin` 里发行版自带的 rust 保留作后备。预置的工具链与目标记录在镜像的
`/etc/agent-rust-toolchains.txt`。

```sh
cargo build --release --target x86_64-unknown-linux-musl   # 目标 std 已预置
cargo build --release --target x86_64-unknown-linux-gnu     # glibc 目标，链接走 x86_64-linux-gnu-cc

# Windows：tier-1 的 x86_64-pc-windows-gnu 能编译链接，但预编译 std 导入的是 Win8+ API
# （实测：WaitOnAddress、WakeByAddress*、GetSystemTimePreciseAsFileTime、ProcessPrng），
# 所以它只适合 Win10+。要 Win7 必须用 tier-3 的 win7 目标 + 从源码编译 std：
cargo +nightly-2026-12-18 build --release \
  --target x86_64-win7-windows-gnu -Z build-std=std,panic_abort
```

两种产物都可以用 `win7-check` 核对——上面那条正是本项目 `scripts/build-win7.sh` 用的路线。
链接器与 flags 在 `/opt/cargo/config.toml` 里配好了，不需要每条命令重复指定。

## 4. Go / JVM / 脚本

- Go 的交叉编译不需要任何额外包：`GOOS=linux GOARCH=amd64 go build`、
  `GOOS=windows GOARCH=amd64 go build`。但 Go ≥1.21 的官方 Windows 支持是 Win10+，
  产出的 exe 不保证能在 Win7 上跑。
- Java 产物（jar）与架构无关；.NET 在 riscv64 上没有可用的 SDK 包。
- 脚本类（Python/Node/Ruby/PHP/R）在来宾里运行，不做"交叉"。

## 5. chroot 的边界

chroot 里的驱动是指向 chroot 内部绝对路径的符号链接，从来宾侧看是悬空的，所以包装命令
把判断和 `cd` 都做在 chroot 里面：`agent-chroot-prepare` 把宿主目录以**同一路径** bind 进去
（`/tmp`、`/home`、`/root` 由 `/etc/fstab` 预置，当前工作目录按需补），然后按路径重新进入
`$PWD`。这两步缺一不可——否则任何相对路径的参数都会在 chroot 里变成 "找不到文件"。bind 需要 root：默认的 root SSH 会话直接可用；非 root 用户请先由 root
执行一次 `agent-chroot-prepare`。要 apt/deb 生态就 `agent-cross` 进 chroot，同样站在原目录。

## 6. 明确没有的东西

- 32 位 Windows/i386 目标：没有用户场景，不在默认模板里；需要时
  `MINGW_I686=1 image/build-mingw-chroot.sh ...` 重建。
- 嵌入式/裸机（arm-none-eabi、riscv-elf、avr、sdcc）：同上，明确不做。
- **纯 C 走 musl 静态**：Alpine 的 `libgcc-static` 只提供 `crtbeginS/crtendS/libgcc.a`，静态 C 需要 `crtbeginT.o/crtend.o/libgcc_eh.a`，只能从整个 x86_64 `gcc` 包里取（57 MB）。所以 musl sysroot 只作为 Rust 的链接驱动保留（Rust 自带 crt 对象，实测可用），C/C++ 用 glibc 那条。真机验收给出的就是这条边界上的失败样子：`x86_64-linux-musl-gcc` 链接普通程序报 `ld.lld: error: cannot open crtbeginT.o … unable to find library -lgcc_eh … cannot open crtend.o`，而 `cargo build --target x86_64-unknown-linux-musl` 正常。**任何面向使用者的说明都不能把 `x86_64-linux-musl-gcc` 和 `x86_64-linux-gnu-gcc` 并列成两条可用的 C/C++ 路线**（0.5.0 的交付 README 就是这样写的，0.5.1 已改）。
- wine：不能在 riscv64 来宾里运行 x86 Windows 程序的实用路径。
- 运行期安装任何包：机器是断网的。
