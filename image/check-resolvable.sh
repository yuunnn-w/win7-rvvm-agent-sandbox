#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# 预解析整份清单：证明"这一套能一起装"，而不只是"每个包名都存在"。
# 需要在已经配置好 /etc/apk/repositories 的 riscv64 环境里跑（构建来宾，或任何机器上的
# riscv64 Alpine chroot —— 构建脚本就是这么用的）。
#
# 为什么需要它：image/check-packages.py 按名字查索引，抓不到互斥关系。0.4.1 第一次构建
# 就是在 provisioning 里才撞上两组冲突：libc++ 要 llvm-libunwind，与清单里的 GNU libunwind-dev
# 互斥；py3-brotlipy 与 aiohttp 依赖的 py3-brotli 互斥。用 --simulate 提前 2 秒就能发现。
set -eu
PACKAGES=${1:-/tmp/agent-dev-packages.txt}
[ -f "$PACKAGES" ] || { echo "no manifest at $PACKAGES" >&2; exit 2; }
names=$(sed '/^[[:space:]]*#/d; /^[[:space:]]*$/d' "$PACKAGES")
count=$(printf '%s\n' "$names" | grep -c .)
if ! out=$(apk add --no-cache --simulate $names 2>&1); then
    printf '%s\n' "$out" | grep -E "conflicts|breaks|unable to select|^  [a-z0-9]" | head -20 >&2
    echo "NOT resolvable as a set: $PACKAGES" >&2
    exit 1
fi
echo "resolvable: $count package names resolve together"
