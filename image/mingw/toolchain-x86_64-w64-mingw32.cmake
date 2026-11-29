# SPDX-License-Identifier: GPL-3.0-only
# CMake 工具链文件：在来宾里交叉编译 Windows x64（最低 Windows 7 SP1）。
# 用法（在 Alpine 来宾里，不在 chroot 里）：
#   cmake -B build -DCMAKE_TOOLCHAIN_FILE=/opt/mingw/toolchain-x86_64-w64-mingw32.cmake
#
# 编译器是 /usr/local/bin 上的包装命令：它们把调用转进 /opt/debian-mingw，并把宿主
# 目录以同样的绝对路径 bind 进去（agent-chroot-prepare），所以 CMake 与编译器看到的是
# 同一套路径。bind 需要 root；非 root 用户请先由 root 执行一次 agent-chroot-prepare。
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)

set(TARGET x86_64-w64-mingw32)
set(CROSS_ROOT /opt/debian-mingw)

find_program(CROSS_CC NAMES ${TARGET}-gcc /usr/local/bin/${TARGET}-gcc)
find_program(CROSS_CXX NAMES ${TARGET}-g++ /usr/local/bin/${TARGET}-g++)
find_program(CROSS_RC NAMES ${TARGET}-windres /usr/local/bin/${TARGET}-windres)
if(NOT CROSS_CC OR NOT CROSS_CXX)
    message(FATAL_ERROR "${TARGET} cross compiler not found; this template was built without image/build-mingw-chroot.sh")
endif()

set(CMAKE_C_COMPILER ${CROSS_CC})
set(CMAKE_CXX_COMPILER ${CROSS_CXX})
if(CROSS_RC)
    set(CMAKE_RC_COMPILER ${CROSS_RC})
endif()
set(CMAKE_FIND_ROOT_PATH ${CROSS_ROOT}/usr/${TARGET})
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)

# Windows 7 SP1 = 0x0601。_WIN32_WINNT/NTDDI_VERSION 决定头文件里可见的 API，
# 但不会阻止已经编译好的对象引用更新的 API —— 所以还要用 win7-check 核对导入表。
add_compile_definitions(_WIN32_WINNT=0x0601 WINVER=0x0601 NTDDI_VERSION=0x06010000)
add_link_options(-static -Wl,--subsystem,console:6.1)
