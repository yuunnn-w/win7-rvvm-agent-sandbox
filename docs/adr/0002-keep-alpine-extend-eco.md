# 0002 来宾发行版保持 Alpine，用 chroot 与 sysroot 补生态

## 背景

来宾是一台被模拟出来的机器（2 vCPU 默认值、模拟 NVMe/网卡）。发行版选择直接决定
首启时间、内存占用和模板体积。目标场景是"断网的开发主机"：SSH 进去编译、跑测试、
起服务。

## 决定

保持 **Alpine 3.24 riscv64**（0.5.0 起为 3.25，决定不变；musl + OpenRC），缺失的生态按"只在需要时引入一份
静态内容"补，而不是换发行版：

- `gcompat`：运行预编译 glibc 二进制。
- `podman`/`buildah`/`skopeo`/`crun`/`passt`：离线 `podman load` 镜像。
- `debootstrap` + `dpkg`，以及模板里预置的 Debian trixie riscv64 chroot：
  提供 Alpine 仓库里没有的交叉编译器（见 0005）。
- `qemu`（用户态）：在 riscv64 来宾里跑 x86_64/arm 的预编译程序。

## 被否决的方案与代价

- **Debian/Ubuntu 作来宾**：apt 生态更"顺"，但实测代价在模拟硬件上很实在——
  基座更大、启动服务更多、首启更慢，而这台机器的全部价值在于随取随用。
  需要 Debian 生态的部分（glibc 交叉链、deb 包）通过 chroot 拿到，只有磁盘代价。
- **换 musl → glibc 只为跑某几个二进制**：`gcompat` 与 chroot 已覆盖，代价不划算。
- 已知能力边界（Alpine 3.24 与 edge 的 riscv64 都没有）：`mingw-w64`、`wine`、
  `dotnet`、`zig`、`bun`、`deno`、`julia`、`shellcheck`、`pandoc`、`tokei`、`kotlin`/`scala`、
  `newlib`、`arm-none-eabi-gcc`。这些要么由 chroot/sysroot 提供，要么明确不做（见 0005）。
  更正一条：`yq` 其实有（`yq-go` / `yq-python`），本轮已装 `yq-go`。
- 同架构但不是所有"最新"都能用：`vite` 8 换用 rolldown，npm 上没有
  `linux-riscv64-musl` 的原生绑定，来宾里启动即报 `Cannot find native binding`；`next`/`nuxt`
  要 swc 的原生二进制，`electron` 要它自己 CDN 上的构建，都不给 riscv64。所以前端那一层
  钉在可用的版本上（`image/agent-npm-offline.txt` 的注释里写明了原因与实测）。

## 验证方式

`docs/VERIFICATION.md` 里的首启时间、服务错误数与工具链实测；
`image/check-packages.py` 保证清单里的包名在受控快照里真实存在。
