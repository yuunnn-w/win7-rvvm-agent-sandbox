# SPDX-License-Identifier: GPL-3.0-only
# CMake 工具链文件：在来宾里交叉编译 Windows x64（最低 Windows 7 SP1）。
# 用法（在 chroot 内）：cmake -DCMAKE_TOOLCHAIN_FILE=/opt/debian-mingw/opt/mingw/toolchain-x86_64-w64-mingw32.cmake ..
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)

set(TARGET x86_64-w64-mingw32)
set(CROSS_ROOT /opt/debian-mingw)

set(CMAKE_C_COMPILER   ${CROSS_ROOT}/usr/bin/${TARGET}-gcc)
set(CMAKE_CXX_COMPILER ${CROSS_ROOT}/usr/bin/${TARGET}-g++)
set(CMAKE_RC_COMPILER  ${CROSS_ROOT}/usr/bin/${TARGET}-windres)

set(CMAKE_FIND_ROOT_PATH ${CROSS_ROOT}/usr/${TARGET})
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)

# Windows 7 SP1 = 0x0601。_WIN32_WINNT/NTDDI_VERSION 决定头文件里可见的 API，
# 但不会阻止已经编译好的对象引用更新的 API —— 所以还要用 win7-check 核对导入表。
add_compile_definitions(_WIN32_WINNT=0x0601 WINVER=0x0601 NTDDI_VERSION=0x06010000)
add_link_options(-static -Wl,--subsystem,console:6.1)
