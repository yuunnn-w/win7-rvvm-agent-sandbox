# Windows 7 兼容性手册

目标：在这台虚拟机里编译出能在 **Windows 7 SP1 x64** 上运行的程序。本文给出规则、工具、以及第三方兼容性库的取舍。

## 1. 三条硬约束

1. **运行时**：产物只能依赖 Win7 自带的 `msvcrt.dll` / `kernel32.dll` / `advapi32.dll` 等。不能依赖 `ucrtbase.dll`、`vcruntime140.dll`、`msvcrXXX.dll`（这些要么需要分发，要么在 Win7 上根本没有）。MinGW-w64 默认就链接 `msvcrt.dll`，所以走 `-static`（或至少 `-static-libgcc -static-libstdc++`）通常就满足这一条。
2. **API 可见性**：编译期定义 `_WIN32_WINNT=0x0601`、`WINVER=0x0601`、`NTDDI_VERSION=0x06010000`，让头文件不暴露 Win7 之后的 API。**注意这只影响头文件**：已经编译好的对象或第三方库照样可能引用新 API，所以必须有第 3 步。
3. **导入表审计**：链接后核对没有 Win8+ 才有的符号。本项目自己的 PE 就是用这条规则把关的（`scripts/build-win7.sh` 里 grep `WaitOnAddress`、`ProcessPrng`、`GetSystemTimePreciseAsFileTime`）。来宾里预置了同样的脚本：

```sh
win7-check myapp.exe            # 输出 ok 或 NOT-Win7 并列出问题
```

另外链接时设置子系统版本，避免 PE 头直接要求 Win8/8.1：`-Wl,--subsystem,console:6.1`。

本项目自己的 `agent-vm.exe` 用 Rust 的 `x86_64-win7-windows-gnu` 目标构建，真机验收读到的 PE 头是
`MajorSubsystemVersion 6 / MinorSubsystemVersion 0`，也就是 **6.0**（本仓库之前的文档写成 6.1，0.5.1 起按实测
更正）。`guest/win7-check` 的门限是 `major*10+minor > 63` 才算问题：子系统版本低于 6.1 只是声明一个更低的
Windows 子系统语义，Win7 照样加载——真机验收的最终判据也是行为性的（这个 PE 在 Win7 上实际加载并运行）。
上面那条 `-Wl,--subsystem,console:6.1` 是给来宾里自己构建的产物用的规则，不是对本项目 PE 的描述。

## 2. 交叉工具链在哪

Alpine 3.25（以及 edge）的 riscv64 仓库**不提供 mingw-w64**。因此 Windows 目标由镜像里的 Debian chroot 提供（构建期一次性生成，见 `image/README.md` 与 `docs/BUILD.md`）：

```
/opt/debian-mingw/usr/bin/x86_64-w64-mingw32-gcc   # C，64 位目标
/opt/debian-mingw/usr/bin/x86_64-w64-mingw32-g++   # C++
/opt/mingw/toolchain-x86_64-w64-mingw32.cmake      # CMake 工具链文件
# 默认只有 x86-64：32 位需要 MINGW_I686=1 重新构建 chroot（两套 runtime 各约 200 MB）
# YY_THUNKS=objs|objs+lib 才会放 YY-Thunks，默认不放（见 §4）
```

**在来宾里不要直接执行 chroot 路径下的程序**：来宾是 musl，chroot 里的二进制是 glibc 的，
连动态加载器都不存在于宿主侧。模板为它们安装了同名包装命令（`guest/chroot-tool`），
并用 `agent-chroot-prepare` 把宿主目录以相同绝对路径 bind 进 chroot，因此用法与普通
命令没有区别：

```sh
# 直接编译（/usr/local/bin 上的包装命令）
x86_64-w64-mingw32-gcc -D_WIN32_WINNT=0x0601 -static \
    -Wl,--subsystem,console:6.1 a.c -o a.exe && win7-check a.exe
# CMake
cmake -B build -DCMAKE_TOOLCHAIN_FILE=/opt/mingw/toolchain-x86_64-w64-mingw32.cmake
# 需要 apt/glibc 生态时进入 chroot
agent-cross
```

x86_64 Linux 目标不走 chroot：那条路线用来宾自带的 clang/lld 加预置 sysroot，
两条路线的对照与示例见 `docs/CROSS-BUILD.md`。

## 3. 各语言能不能产出 Win7 程序
| 语言 | 结论 | 做法 |
|---|---|---|
| C / C++ | ✅ | 上面的 MinGW-w64 交叉链 + §1 三条 |
| Rust | ✅ 走 tier-3 的 win7 目标 | 实测（0.3.0，来宾内）：`cargo build --target x86_64-pc-windows-gnu` 能编译链接，但产物导入 `WaitOnAddress`/`WakeByAddressSingle`/`WakeByAddressAll`/`GetSystemTimePreciseAsFileTime`/`ProcessPrng` —— 全是 Win8+，`win7-check` 会判 NOT-Win7。所以 Win7 必须用 `x86_64-win7-windows-gnu` + `-Z build-std=std,panic_abort`（本项目的 PE 就是这么造的）。镜像里预置了 stable 1.100.1 与钉住的 `nightly-2026-12-18`（含 `rust-src`），两条路离线都可用；`+nightly` 只在需要 build-std 时用 |
| Go | ❌ | Go 1.21 起官方只支持 Windows 10+（见 Go wiki 的 Minimum Requirements），1.26 产出的 exe 在 Win7 上不能保证运行。要 Win7 只能 Go ≤1.20，而 riscv64 仓库里没有该版本 |
| C#/.NET | ❌ | riscv64 无 dotnet 包 |
| 在 VM 里运行 .exe 做测试 | ❌ 不实际 | riscv64 上跑 x86 Windows 程序需要用户态 x86 模拟器 + wine，Alpine riscv64 没有 wine 包。验证靠 `win7-check` + 真机测试 |

## 4. VC-LTL5 与 YY-Thunks 的取舍

两者的定位完全不同，结论是：**一个只写进文档，一个内置进工具链。**

### VC-LTL5（Chuyu-Team/VC-LTL5，EPL-2.0）

把 MSVC 编译产物改为链接系统自带的 `msvcrt.dll`（或 `ucrtbase.dll`），从而去掉 `msvcrXXX.dll`、`api-ms-win-crt-*.dll` 这类运行时分发依赖，同时减小体积（README 给出 C++ 约 −30%、C 约 −50%），并可回溯到 XP RTM。

**不内置**，理由不是许可（EPL-2.0 允许商用、可静态链接）而是**工具链前提**：它是 MSVC 的运行时替身，通过 VS 属性表 / NuGet（还有 `vc-ltl` crate 用于 Rust 的 MSVC target）接入，需要 `cl.exe`/`clang-cl` 与 VC/Windows SDK 头库。我们的交叉链是 MinGW-w64，**默认已经链接 `msvcrt.dll`**——VC-LTL 要解决的问题在这条路线上不存在。

什么时候该用它：如果用户在 Windows 上（或另建 MSVC/clang-cl 流程）开发，又要在 Win7/XP 上分发，VC-LTL 是比"静态链接 CRT"更省体积的做法。这种项目请把 §1 的审计当成验收手段。

### YY-Thunks（Chuyu-Team/YY-Thunks，MIT，仍在活跃维护）

用 `LoadLibrary`/`GetProcAddress` + 回退实现把新 API 补上（`GetTickCount64`、`DecodePointer`/`EncodePointer`、`RegDeleteKeyEx`、`WaitOnAddress` 等），**不改源码**、纯链接期开关。

**默认不内置**——实测它在我们的 MinGW 路线上链不上（见 §5）：它的 `.obj` 是 MSVC 生成的，引用 MSVC 的 C++ 运行时符号（`??_7type_info@@6B@`、`??_R2IUnknown@@8`），mingw 的 GNU `ld` 直接报未定义引用。

它真正的用武之地是 **MSVC / clang-cl + lld-link** 那条路线（官方也是按这两种链接器给用法）。如果哪天走那条路，按需只取需要的那一个文件即可：`objs/x64/YY_Thunks_for_Win7.obj` 是 6.5 MB，整套 objs 解出来是 96 MB。所以脚本里保留 `YY_THUNKS=none|objs|objs+lib` 开关，默认 `none`。

用法与限制（按官方文档）：

- MSVC link：直接加 `objs\<arch>\YY_Thunks_for_Win7.obj`（本项目目标是 6.1.7601），并设链接器 `Minimum Required Version = 6.1`。
- lld-link：用 `YY-Thunks-Lib`（214 MB，默认**不**内置，需要时 `YY_THUNKS=objs+lib` 重新构建 chroot），加 `-LIBPATH:<root>/lib/6.1.7601.0/x64`（顺序要在 Windows SDK 之前）与 `-SUBSYSTEM:CONSOLE",6.1"`。
- **DLL 必须额外设置入口点**，否则 `thread_local` 在旧系统上可能崩溃：`-ENTRY:DllMainCRTStartupForYY_Thunks` 加上对应的 `/alternatename:`。
- 官方只背书 MSVC link 与 lld-link。我们用 MinGW 的 GNU `ld` 实测**不通过**，所以不要把 YY-Thunks 当作 MinGW 方案的一部分。

## 5. 实测结论（2026-11-30，Debian trixie **riscv64** chroot，经 binfmt 构建）

| 步骤 | 结果 |
|---|---|
| `debootstrap --arch=riscv64 --variant=minbase trixie` | 成功，844 秒，基座 198 MB |
| 装 `gcc-mingw-w64-x86-64` / `g++-mingw-w64-x86-64` / `mingw-w64-tools` + cmake/ninja/pkg-config/make | 成功（GCC 14.2.0-17+27，win32 与 posix 两种 runtime），chroot 合计 **617 MB**；再加 i686 一套会多约 200 MB，因此脚本里 `MINGW_I686` 默认关闭 |
| `MessageBoxA` 程序，`-D_WIN32_WINNT=0x0601 -static -Wl,--subsystem,console:6.1` | ✅ 产物只导入 **KERNEL32.dll / USER32.dll / msvcrt.dll**，禁用项计数 **0**（即 §6 审计通过，无需额外运行时） |
| `WaitOnAddress` 程序（Win8+ API） | ❌ **链接期就失败**：`undefined reference to 'WaitOnAddress'` —— mingw-w64 的导入库里没有它 |
| 同一程序链上 `YY_Thunks_for_Win7.obj`（x64，6.5 MB） | ❌ `undefined reference to ??_7type_info@@6B@` / `??_R2IUnknown@@8`：MSVC 生成的对象，GNU ld 链不动 |

由此得到两条重要结论：

1. **MinGW 路线的 Win7 兼容性主要由链接器保证**：新 API 根本不在它的导入库里，误用会在链接时报错，而不是等到 Win7 上启动失败。`win7-check` 因此是第二道确认（也用于检查别人给的 .exe/.o 与运行时依赖），不是第一道防线。
2. **VC-LTL 的目标在这条路线上天然成立**（只链 msvcrt.dll，不引入 UCRT/vcruntime），所以不需要它；YY-Thunks 属于 MSVC/lld-link 生态的工具，不内置。

未验证：`clang -target x86_64-pc-windows-msvc` + `lld-link` + MSVC/Windows SDK 头这条组合——riscv64 上没有对应的 SDK 包，要走这条路得自己带 sysroot，届时再评估 YY-Thunks 与 VC-LTL。

## 6. 维护规则

- 新增"禁用 API"条目要同时改 `scripts/build-win7.sh` 与 `guest/win7-check`，两处保持一致。
- chroot 的版本、包列表与 YY-Thunks 版本都记录在镜像里（`/etc/agent-chroot-packages.txt`、`image/build-mingw-chroot.sh` 中的 `YY_TAG`），升级时同步更新本文与 `docs/SUPPLY_CHAIN.md`。
- chroot 里只装交叉编译需要的东西，不放 Windows 侧的 IDE/运行时；不新增常驻服务。
