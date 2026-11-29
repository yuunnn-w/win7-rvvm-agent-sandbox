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

## 2. 交叉工具链在哪

Alpine 3.24（以及 edge）的 riscv64 仓库**不提供 mingw-w64**。因此 Windows 目标由镜像里的 Debian chroot 提供（构建期一次性生成，见 `image/README.md` 与 `docs/BUILD.md`）：

```
/opt/debian-mingw/usr/bin/x86_64-w64-mingw32-gcc   # C
/opt/debian-mingw/usr/bin/x86_64-w64-mingw32-g++   # C++
/opt/debian-mingw/usr/bin/i686-w64-mingw32-*       # 32 位目标
/opt/mingw/toolchain-x86_64-w64-mingw32.cmake      # CMake 工具链文件
/opt/yy-thunks/                                    # 可选，见 §4
```

```sh
# 直接编译
/opt/debian-mingw/usr/bin/x86_64-w64-mingw32-gcc -D_WIN32_WINNT=0x0601 \
    -march=x86-64 -static -Wl,--subsystem,console:6.1 a.c -o a.exe && win7-check a.exe
# CMake
cmake -DCMAKE_TOOLCHAIN_FILE=/opt/mingw/toolchain-x86_64-w64-mingw32.cmake ..
```

## 3. 各语言能不能产出 Win7 程序

| 语言 | 结论 | 做法 |
|---|---|---|
| C / C++ | ✅ | 上面的 MinGW-w64 交叉链 + §1 三条 |
| Rust | ⚠️ 需要 nightly | 上游 `x86_64-pc-windows-*` 的预编译 std 会用到 Win8+ API。本项目的 PE 就是用 `x86_64-win7-windows-gnu` + `-Z build-std=std,panic_abort` 造的，这套只存在于 nightly。来宾里预置 stable 1.96，要复制这个做法需要预置 nightly + `rust-src`（`rustup` 已在清单里，构建期预热） |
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

**内置（objs 形式，约 21.8 MB）**，因为它解决的是 §1 第 2 条挡不住的那类问题：当你的依赖（第三方库、预编译对象）引用了 Win8+ API，光设 `_WIN32_WINNT` 没用，而手写 shim 很累。它的价值正好补上"避免新 API"这条硬约束的缺口。

用法与限制（按官方文档）：

- MSVC link：直接加 `objs\<arch>\YY_Thunks_for_Win7.obj`（本项目目标是 6.1.7601），并设链接器 `Minimum Required Version = 6.1`。
- lld-link：用 `YY-Thunks-Lib`（214 MB，默认**不**内置，需要时 `YY_THUNKS=objs+lib` 重新构建 chroot），加 `-LIBPATH:<root>/lib/6.1.7601.0/x64`（顺序要在 Windows SDK 之前）与 `-SUBSYSTEM:CONSOLE",6.1"`。
- **DLL 必须额外设置入口点**，否则 `thread_local` 在旧系统上可能崩溃：`-ENTRY:DllMainCRTStartupForYY_Thunks` 加上对应的 `/alternatename:`。
- 官方只背书 MSVC link 与 lld-link。用 MinGW 的 GNU `ld` 直接链 MSVC 的 `.obj` 在 x64 COFF 上通常可行但不在其支持声明里；我们在构建期实测，结果写在这里（见 §5）。不通过时的稳妥做法：用 `clang++ -fuse-ld=lld`（`lld` 已在预置清单里）走 lld 路线。

## 5. 实测结论

（构建期验证后填写：chroot 体积与耗时、交叉编译产物通过 `win7-check`、以及 `x86_64-w64-mingw32-gcc` 直接链 `YY_Thunks_for_Win7.obj` 是否成功；失败则给出 `clang++ -fuse-ld=lld` 的可用命令行。）

## 6. 维护规则

- 新增"禁用 API"条目要同时改 `scripts/build-win7.sh` 与 `guest/win7-check`，两处保持一致。
- chroot 的版本、包列表与 YY-Thunks 版本都记录在镜像里（`/etc/agent-chroot-packages.txt`、`image/build-mingw-chroot.sh` 中的 `YY_TAG`），升级时同步更新本文与 `docs/SUPPLY_CHAIN.md`。
- chroot 里只装交叉编译需要的东西，不放 Windows 侧的 IDE/运行时；不新增常驻服务。
