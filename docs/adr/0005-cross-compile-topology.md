# 0005 交叉编译：Windows 走 Debian chroot，x86_64 Linux 走 clang + sysroot

## 背景

来宾是 riscv64。用户的两个产出目标是：跑在 **Win7 SP1 x64** 上的程序（这个项目自身
就是其中之一），以及跑在 **x86_64 Linux 主机**上的程序。断网部署意味着交叉工具链必须
在构建期进镜像，且运行期不能再下载任何东西。

已实测的仓库现实（Alpine 3.24 与 edge 的 riscv64，Debian trixie 的 riscv64）：

- Alpine riscv64 **没有** `mingw-w64`（也没有 wine/dotnet/zig）。
- Debian trixie riscv64 **有** mingw-w64 交叉链（`gcc-mingw-w64-x86-64`，GCC 14.2），
  但**没有**面向 x86-64 的交叉 gcc（`gcc-x86-64-linux-gnu` 不在该归档里，只有
  `*-amd64-cross` 的运行时库）。
- 来宾自带的 `clang22`/`lld22` 有 X86 后端——编译别的架构只需要目标系统的头和库。

## 决定

两条路各用最小的机制：

1. **Windows 目标**：`image/build-mingw-chroot.sh` 生成 Debian trixie riscv64 chroot
   （`/opt/debian-mingw`），只装交叉编译器与 mingw 运行时；默认仅 x86-64。
   来宾通过 `guest/chroot-tool` 的包装命令访问它（按 `$0` 选程序）。
   `guest/agent-chroot-prepare` 把宿主目录以**同一路径** bind 进 chroot，包装命令再在
   chroot 内按路径 `cd "$PWD"` —— 少了这一步，chroot 之后原工作目录在新根里没有名字，
   所有相对路径的参数都会失败（实测：`cc1: fatal error: h.c: No such file or directory`）。
   chroot 内的驱动还是指向 `/etc/alternatives/...` 的绝对符号链接，所以"程序是否存在"
   也只能在 chroot 里判断。`agent-cross` 用同样的方式打开 chroot 本身。
2. **x86_64 Linux 目标**：`image/build-x86-linux-sysroot.sh` 解出
   `/opt/sysroot-x86_64-linux-gnu`（Debian trixie 的 `libc6-dev-amd64-cross`、
   `libgcc/libstdc++-14-dev-amd64-cross`、`linux-libc-dev-amd64-cross`、
   `libc6-amd64-cross`，约 70 MB）；包装命令默认 `-fuse-ld=lld -static`，实测 C 与
   C++ 产物直接在 x86_64 Linux 上运行。另外解出
   `/opt/sysroot-x86_64-linux-musl`（Alpine x86_64 的 musl-dev/musl/linux-headers/
   libstdc++-dev/libgcc-static，约 47 MB）**只用于 Rust 的 musl 目标**：Rust 自带
   crt 对象所以这条能链；纯 C 走它会缺 `crtbeginT.o/crtend.o/libgcc_eh.a`
   （Alpine 的 `libgcc-static` 只有共享变体，补齐要拉 57 MB 的整个 gcc）。
   编译器就是来宾自己的 clang/lld。
3. **Rust**：`image/preseed-rustup.py` 预置 stable 与钉住的 nightly（含 `rust-src`）
   以及 Windows/x86_64-Linux 目标 std；`/usr/local/bin` 下放包装命令，非登录的
   `ssh host cargo ...` 也能用。Win7 用 `x86_64-win7-windows-gnu` + `-Z build-std`，
   与 `scripts/build-win7.sh` 一致。
4. **审计防线**：`guest/win7-check` 检查产物的导入表与运行时依赖，禁用 API 清单与
   `scripts/build-win7.sh` 保持一致。

## 被否决的方案与代价

- **32 位 Windows 目标（i686 mingw）**：两套 runtime 各约 200 MB，用户明确没有 32 位
  需求。需要时 `MINGW_I686=1` 重新构建 chroot 即可，不改代码。
- **嵌入式/裸机交叉链（arm-none-eabi + newlib、sdcc、avr）**：可行（Debian riscv64 有
  `gcc-arm-none-eabi` + `libnewlib-arm-none-eabi`），但安装体积实测约 900 MB，用户明确
  没有嵌入式需求，不做。
- **把整个 Debian 装成来宾**：为 1% 的包重写 99% 的启动与体积（见 0002）。
- **让 chroot 直接 exec**：musl 来宾无法执行 glibc 二进制（连动态加载器都不存在），
  这正是旧版本 `/usr/local/bin` 软链接方案失败的原因。
- **给 chroot 里的 mingw 配 YY-Thunks/VC-LTL**：`.obj` 带 MSVC 的 RTTI/vftable 符号，
  GNU ld 链不上；VC-LTL 是 MSVC 运行时的替身，MinGW 产物本来就只链 `msvcrt.dll`。
  见 `docs/WIN7-COMPAT.md`。

## 验证方式

`docs/VERIFICATION.md` 的交叉编译一节：来宾内产出 PE → `win7-check` 审计；
故意引用 `WaitOnAddress` 必须在链接期失败；x86_64 产物在来宾里用 `qemu-x86_64`
跑一次，再复制到 x86_64 主机上跑一次。
