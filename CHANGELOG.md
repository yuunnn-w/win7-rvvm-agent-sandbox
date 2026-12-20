# 变更记录

## 0.5.1 — 2026-12-20

真实 Windows 7 SP1 x64 上的第一次端到端验收（原文收录在 `docs/field-reports/2026-12-20-win7-sp1-x64.md`）
结论是"通过（有条件）"：主使用路径全部成立，另给出 1 个崩溃类缺陷与 6 类文档不符／易用性问题。这一版逐条修掉它们。
**系统镜像、内核、预置工具链、配置格式与默认硬件都没有变**——交付包里的 `agent-template.img` 与 0.5.0 是同一份，
变的只有 `agent-vm.exe`。

- **`start` 不再"陪着"VM（验收 §7.4 前半）**。`start` 的后台子进程以前会继承调用方的标准句柄：CreateProcess 除了
  `STARTF_USESTDHANDLES` 明确给的三个，还会把父进程所有"可继承"的句柄复制进子进程，于是捕获 `start` 输出的一方
  （Python `subprocess.run(capture_output=True)`、shell 的 `$(…)`）要等到 VM 退出才看到 EOF——真机量到 14 m 51 s 的
  "驻留"。本机把它钉死成可判定的形式：`Popen.communicate()` 60 秒超时，而 `poll()` 早已是 0（CLI 进程已经退出，
  是管道被孙进程握着）。现在 `start` 在 spawn 期间清掉自己三个标准句柄的 `HANDLE_FLAG_INHERIT`，spawn 完立刻恢复。
- **二次 `start` 说清是谁在跑（§7.4 后半）**：先看实例记录里那个进程是否还活着，直接答
  `a VM is already running for <disk> (pid <n>)`（退出码 5），不再走到"创建启动日志被拒绝"那一步。
- **启动日志的名字被占住时改名**：Windows 的删除要等最后一个句柄关闭，同名 `CreateFile` 返回
  `ERROR_ACCESS_DENIED`——真机上那次 start 失败的全部信息就是"拒绝访问 (os error 5)"。现在退到
  `<instance>.start.log-<pid>`。
- **配置不再被写成 `"\\?\D:\…"`（§7.6 后半）**：路径改用 `GetFullPathNameW` 规范化而不是 `canonicalize()`；读配置时
  把旧版本写进去的 verbatim 形式还原成普通绝对路径；写回时仍是**相对配置文件**的写法。超过 260 个字符的路径保留
  verbatim 前缀——那是 Windows 7 唯一接受的长路径形式。对照实验：同一个交付目录里 0.5.0 的 exe 写回
  `disk = "\\\\?\\D:\\…"`，0.5.1 写回的仍是 `disk = disk/agent-vm.img`。
- **崩溃不再无声（§7.1）**。这台 Win11 开发机上 60 种启动组合（`close_fds` × stdin/stdout 形态 ×
  DETACHED／NEW_CONSOLE／NO_WINDOW／NEW_GROUP × cwd）都没能复现那次 `0xC0000005`，说明它是那一台机器上的问题；
  能确定的是它"没有输出"。这一版做两件事：(1) 未处理的异常先写一行诊断再按 7 退出——
  `agent-vm[Backend]: unhandled exception 0xc0000005 access=read address=0x10 image_offset=0x…`，其中偏移是相对
  本镜像的，ASLR 下仍然可用；字段偏移不靠记忆，用一份 C 探针实测：`sizeof(EXCEPTION_RECORD)=152`、
  `offsetof(ExceptionInformation)=32`、`offsetof(CONTEXT, Rip)=0xF8`。(2) 启动时若父进程留下的标准句柄是
  NULL／INVALID，先换成真正的 `NUL` 句柄再干活。`agent-vm crash-probe` 就是让你在真机上用一条命令确认这条路径。
  **根因仍未证实**：下一次真机运行给出的 `image_offset` 才是能定位到代码的那条信息。
- **`inspect` 在运行时说明该怎么做（§7.2）**：行为没变（运行中的 VM 独占这张盘，`--hash` 与客户机文件系统两个
  数字读不出来），但消息现在写"先 `stop`，或检查备份副本"，并指向 `health` 的 `disk_free_bytes`。
- **交付 README 不再把 `x86_64-linux-musl-gcc` 并列成可用的 C/C++ 路线（§7.3）**：按 `docs/CROSS-BUILD.md` §6 的
  边界写清楚，并把真机看到的链接错误原文写进那份文档。
- **文档数字按实测更正（§7.5）**：本项目 PE 的子系统版本是 **6.0**（`guest/win7-check` 的门限是
  `major*10+minor > 63`）；README／BUILD 的预置规模改成"458 条清单 → 2117 个包 / 7071.6 MiB"，工具版本改用真机
  在来宾里读出来的那一组（GCC 15.2.0、Clang 23.1.6、rustc 1.100.1、go1.27.5、Python 3.14.11、Node 26.15.1、
  OpenJDK 25.0.5.1、Ruby 4.0.10、PHP 8.5.14、Lua 5.5.1）。
- **交付包带校验清单（§7.7）**：`SHA256SUMS` 覆盖 exe／模板／配置／私钥，并记下对应的构建提交与日期。
- **`--help` 补成第一次接触的说明书**：FIRST USE 段、`version`／`help` 自己也进命令表、退出码表、`crash-probe`。
- **`run` 的结束码写进文档**：来宾自己 `poweroff` 是 0，被外部要求停下（`stop`、Ctrl-C）是 130——这是既有行为，
  之前只在 `docs/VERIFICATION.md` 的一句话里出现过。
- **门禁**：`test/report-checks.py` 把这份验收报告 §10 的判据写成可重跑的一组检查（本机 **29 PASS / 0 FAIL**）；
  `release.yml` 的 Wine win7 冒烟门禁加了两条——以 `cmd.exe` 为父进程调用 `health` 必须给 4 而不是崩溃，
  `crash-probe` 必须给 7 并带那行诊断。Rust 侧新增测试：verbatim 路径读回、配置保持相对 `disk`、启动日志回退名、
  平台侧 `absolute_path`。

## 0.5.0 — 2026-12-19

把整套固定输入升到 2026-12 的最新版，并第一次打出开箱即用的 `交付包/`（exe + 模板 + 配置 + 私钥 + README）。
运行期语义、命令行、配置文件格式、默认盘容量（24 GiB）都没变；不新增常驻进程。

- **Alpine 3.24.4 → 3.25.1**（minirootfs SHA-256 `a063c755…`）：清单 457 条按 3.25 索引重验，并在 chroot 里
  `apk add --simulate` 整套预解析通过；`apk add` 最终解析为 **2117 个包 / 7071.6 MiB**（0.4.1 是 2114 / 6401.5；第一次 2115 个包，之后加了 `exiftool`）。
  跟着发行版走的版本化包名：`clang22`/`llvm22`/`lld22` → **`clang23`/`llvm23`/`lld23`**（23.1.6）、
  `openjdk21-jdk` → **`openjdk25-jdk`**（25.0.5）、`lua5.4` 及扩展 → **`lua5.5`**（5.5.1；provisioning 的约定名
  链接同步为 `lua`/`luac`→5.5、`luarocks`/`busted`→5.5）。随发行版一起升级的还有 GCC 15.2、Node 26.15.1、
  Python 3.14.11、Go 1.27.5、PHP 8.5.14、Ruby 4.0.10、Rust 1.100.1、PostgreSQL 19。
- **内核 6.18.65 → 6.18.68**（仍在 6.18 LTS 线，见 ADR 0001）。kernel.org 已发布而 TUNA 尚未同步（404），
  本轮构建改用 `cdn.kernel.org`（`AGENT_LINUX_MIRROR` 本来就是参数）。
- **RVVM `abb3ace2` → `0056633b`**（2026-12-15 master），归档 SHA-256 `5e6fe3ec…`，`src/lib.rs` 同步。
- **LLVM-MinGW 20261117 → 20261215**（clang 23.1.8，SHA-256 `39779934…`）；`build-win7.sh` 的 `lib/clang/23` 路径不变。
- **Rust nightly-2026-11-28 → nightly-2026-12-18**（1.102.0-nightly；`rust-toolchain.toml`、CI/release 工作流、
  `preseed-rustup.py` 默认值、文档同步）；预置的 stable 通道是 1.100.1。
- **npm**：全局 CLI 4 项（eslint 10.17.0、prettier 3.10.3、typescript 7.1.2、tsx 4.23.16）与前端/后端库
  32 项升到最新（vue 3.5.48、svelte 5.61.1、rollup 4.71.1、postcss 8.5.35、cssnano 10.2.0、framer-motion 15.0.3、
  ky 2.3.0、jsdom 31.3.0、fastify 5.12.10、ioredis 6.2.0 …）。仍然钉住：
  `vite` 7.3.8 / `@vitejs/plugin-react` 5.2.0（vite 8 的 rolldown 没有 linux-riscv64 原生绑定）、
  `tailwindcss` 3.4.19（v4 需要 lightningcss 原生绑定）、**`sass` 1.109.0**——sass 2.x 虽是纯 JS，但
  vite 7.3.8 的 `peerOptional` 只接受 `^1.70.0`，装 2.1.0 会让整层 `npm install` 直接 ERESOLVE 失败
  （0.5.0 第一次构建实测；教训与 0.4.0 的 `@vitejs/plugin-react` 6 相同：钉版本要连 peer 一起看）。
- **RVVM 本地一行补丁**（`scripts/build-rvvm.sh` 解包后幂等应用）：上游 `utf8_decode_code_point` 的 3/4 字节续字节掩码
  写成 `0x1F`（应为 `0x3F`），`交`/`付` 这类汉字（续字节带 `0x20` 位）的路径被解成不存在的码点，`rvopen()` 报
  `ERROR_PATH_NOT_FOUND (3)`——在 `交付包/` 目录里启动时暴露（`虚拟机` 恰好不触发）。修后重建 RVVM 与 PE，
  交付包目录冒烟测试（start → 22 发布 → `ssh -i root-key.pem` → stop）通过。
- **GitHub Actions**：`actions/checkout@v4` → `@v7`，`actions/upload-artifact@v4` → `@v7`。
- **模板**：24 GiB 逻辑，文件系统已用 **13.80 GiB**（+2 GiB swap = 15.80；120% 门禁需要 18.96 ≤ 24 ✓）；
  SHA-256 `d13ae7cb…`。**PE**：SHA-256 `0335846f…`（5,549,568 字节，导入表仍只有 6 个 Win7 DLL）。
- **交付包**（工作区 `交付包/`，不在仓库内）：`agent-vm.exe`、`agent-template.img`、`agent-vm.ini`
  （4 vCPU / 4096 MiB / 24 GiB / `key = root-key.pem`）、`root-key.pem`、`README.md` 五件，复制到 Win7 机器双击即可用。

### 验证（最终产物上，2026-12-19 晚）

PE `0335846f…` + 模板 `d13ae7cb…` 在真实 RVVM 来宾上跑完整八段链：`final` rc=0（start 16s / stop 8s）、
`ecology-check` **75/0 + 100/100**（75 项语言生态 + 25 项新增能力全过）、`caps-check` 17/1（唯一 FAIL 是 0.3.1 起记录的
NAT 规则打断 SSH 的已知限制）、`run-cli-checks` **44/0**、`cross-check` rc=0、`probe-serial` rc=0（同盘 stop→start +20s）、
`reboot` rc=0（28s 二次引导）、`stability` rc=0（discard 回收 1023 MiB、backup→verify→restore→restored-boot-ok、
2 次启停 up=17/16s down=7/5s）。完整记录见 `docs/VERIFICATION.md` 的 0.5.0 一节。真实 Win7 SP1 上的交互仍未验证。

升级过程暴露并修掉的兼容问题：RVVM utf8 解码掩码（中文目录下打不开串口日志/磁盘，见上）；sass 2.1.0 与 vite 7 的 peerOptional 冲突（回退 1.109.0）；Alpine 3.25 里
`Image::ExifTool` 不再被别的包顺带拉进来（清单加 `exiftool`）；fakeredis 2.36.0 在 Python 3.14 + redis-py 8.2 上
一构造客户端就崩（provisioning 打一行兼容补丁，等发行版升到 ≥2.41 自动失效）；header-only 编译检查在 GCC 15 +
RVVM JIT 下超过 300 秒（检查阈值改 900 秒，chroot 原生实测 46 秒，不是产品缺陷）。

## 0.4.1 — 2026-12-01

用户问"工具链和库够不够用"，把话说到实测为止：这一轮补的是**真实存在的空洞**，不是"再多装一点"。全部改动仍在镜像里，不新增任何常驻进程。

- **C/C++ 与后端库**（清单 405 → 457 条，装机 2003 → **2114 个包**）：`poco`（网络/JSON/加密/HTTP server 一站式）、
  `rocksdb`、`asio`、`rapidjson`、`cxxopts`、`inja`、`cereal`、`msgpack-cxx`、`libwebsockets`。
  顺带把本来已在盘上、但之前没说清的说清楚：VTK、GDAL/GEOS/PROJ、HDF5/NetCDF、OpenBLAS/SuiteSparse/ARPACK/FFTW、
  Armadillo/Eigen、oneTBB、libuv、hiredis、unixODBC、LMDB、OpenCV 全套（含 dnn）——它们作为依赖早就存在。
- **数值 / 优化 / 数论 / 单位**：`flint`、`nlopt`、`glpk`、`pari`、`udunits`、`gdal-dev`。
- **调试与测试能力（0.4.0 实测出的空洞）**：
  - `compiler-rt` → **clang 的 ASan/UBSan 现在可用**（实测 `-fsanitize=address` 报出堆越界、`-fsanitize=undefined` 报出除零）。
    同时记下一个不是我们能改变的事实：**这个发行版的 gcc 不带 libasan/libubsan**（`gcc` 的 `.apk` 里搜不到 libasan），
    所以 GCC 路线的 sanitizer 不可用——要 sanitizer 就用 clang。
  - `catch2-3`、`doctest`、`gdb-dashboard`（此前 C++ 测试框架只有 gtest/gmock）。
- **诊断与检索**：`socat`、`sysstat`(iostat)、`mtr`、`iperf3`、`ast-grep`、`actionlint`、`pgcli`/`mycli`/`litecli`。
- **Python 科学链**：`py3-xarray`、`py3-gdal`、`py3-reportlab`、`py3-textual`、`cython`、`maturin`、
  `py3-orjson`/`zstandard`/`lz4`、`py3-pytest-benchmark`、`py3-fakeredis`。
- **Node 离线层 +20**（51 → 71 项）：express 5、fastify、socket.io、ws、pg、ioredis、ajv、yup、dompurify、marked、
  jest、supertest、chart.js、echarts、d3，加 TS 需要的 `@types/*`。npm 缓存 473 MB → **555 MB**。
  有意没做：Go 的 module cache（实测 12 个常用模块 = **1.0 GB**）与 cargo registry（16 个常用 crate = **400 MB**）。
- **本地 apk 索引现在签名**（`image/keys/agent-vm-repo.rsa{,.pub}` 随仓库固定）：0.4.0 的实测结论是未签名索引下
  `apk fix --no-network` 会 `[APK unavailable, skipped]`、删掉的文件回不来；签名之后不带任何标志就能修好。
  签名是确定的（`SOURCE_DATE_EPOCH` + RSA PKCS#1 v1.5，实测同一索引签两次哈希相同），不破坏模板可复现性。
  `provision-agent-dev.sh` 同时会把 `/etc/apk/keys` 里不属于任何包、也不是我们这把的密钥清掉——试验留下的密钥
  曾跟着 rootfs 进过一次构建，这次被抓到。
- **新增门禁 `image/check-resolvable.sh`**：在 chroot 里 `apk add --no-cache --simulate` 整份清单。
  为什么需要：`check-packages.py` 只能证明每个包名存在。这一轮第一次构建就是在 provisioning 里才撞上两组互斥——
  `libc++` 要 llvm-libunwind，与清单里的 GNU `libunwind-dev` 互斥；`py3-brotlipy` 与 aiohttp 依赖的 `py3-brotli` 互斥。
  两组都从清单里去掉了（C++ 在这台机器上走 musl + libstdc++，libc++ 不是必要路径），并写进清单注释。
- **规模**：模板仍是 24 GiB 逻辑；文件系统已用 12.47 → **12.92 GiB**，工作盘加 2 GiB swap 后 14.92 GiB，
  120% 门禁需要 17.90 GiB —— 24 GiB 通过（`docs/adr/0006` 的判断没变）。

默认盘容量、网络语义、交叉链、reboot、swap 这些 0.4.0 的行为都没改；`agent-vm` 的命令行与配置文件也没有新增项。

## 0.4.0 — 2026-12-01


延续同一目标：这台机器要更像一台真的 Linux 开发主机。这一轮全部改在镜像里，**不增加任何常驻进程**，
并且把默认工作盘从 16 GiB 提到 24 GiB（`docs/adr/0006`）。

- **各语言生态一次装全**：`image/agent-dev-packages.txt` 248 → **405 条**，解析后从 1340 个包到
  **2009 个包**（`apk add` 报 `6125.3 MiB in 2009 packages`）。新增覆盖面：
  Python 的科学/数据栈（scipy、matplotlib、scikit-learn、statsmodels、sympy、networkx、opencv、
  pillow、pyarrow、h5py、dask、nltk、shapely、seaborn）、Web 与数据库栈（django、fastapi+uvicorn+gunicorn、
  sqlalchemy+alembic、psycopg、pymysql、redis、celery、httpx、aiohttp、websockets、pydantic、boto3、
  paramiko、cryptography、lxml、beautifulsoup4、openpyxl…）、notebook 的程序化层（nbformat/nbclient/
  jupyter_client）、打包与发布（poetry、twine、flit、installer）、开发工具（mypy、black、isort、flake8、
  pylint、ruff、coverage、pytest 插件、hypothesis、tox、ipython、sphinx、mkdocs）；
  Rust 的 cargo 子命令与工具（cargo-audit/deny/edit/nextest、cbindgen、just、hyperfine、mdbook、taplo、
  watchexec、gitui、delta）；Go 的（golangci-lint、staticcheck、go-task、gotestsum、gojq）；
  Ruby（bundler、rspec、nokogiri、pg、sqlite3、active_support…）、PHP 扩展与 phpunit、
  Lua（luarocks + cjson/lpeg/posix/lsqlite3/busted）、Perl（DBI/JSON/LWP/Mojolicious/YAML/Test::More）；
  跨语言工具（`gh`、pre-commit、shfmt、yamllint、check-jsonschema、datamash、yq（`yq-go`）、
  include-what-you-use、gcovr、lcov、uncrustify、astyle、cmake-extras、sqlite-analyzer）。
- **PHP 整层统一到 8.5（实测出来的不一致）**：清单原本给 `php84` 装扩展，但 `phpunit` 依赖虚拟包 `php`，
  在 3.24 上解析到 8.5 —— 来宾里实测 `php -v` = PHP 8.5.13，而 mbstring/intl/redis/xdebug 只装在 8.4 上，
  默认解释器其实是个空壳。现在整层换成 `php85*`（23 个扩展/子包，`php85 -m` 与 `php -m` 同一套），
  并把验收项改成对 `php -m` 逐项要求，缺一个就 FAIL。
- **命令名对齐（实测出来的坑）**：`go-task` 的入口叫 `go-task`、Lua 的入口带版本（`luarocks-5.4`、`busted-5.4`），
  而 `/usr/bin/lua` 归 **Lua 5.1** —— 于是 `lua -e 'require"cjson"'` 一定失败（模块装的是 `lua5.4-*`）。
  provisioning 现在放五个约定名链接：`lua`/`luac` → 5.4、`luarocks`/`busted` → 5.4、`task` → `go-task`
  （只是符号链接，不增加进程）。同时把 **`perl-image-exiftool` 从清单里去掉**：这个包在 v3.24 riscv64 的 `.apk` 里
  没有任何 `/usr/bin` 入口（实测 tar 列表里没有可执行文件），只有一个 Perl 模块——
  而模块本身在盘上可用（实测 `perl -MImage::ExifTool` → 13.55），所以功能没丢，丢的是"以为有 exiftool 命令"这个错觉。
- **Node 前端栈分两层**（Alpine 不打包这些）：`image/agent-npm-packages.txt` 的 9 个全局 CLI 装到
  `/usr/local`（eslint 10.16.0、prettier 3.10.1、**typescript 7.0.2**、vite 7.3.8、tsx、nodemon、c8、
  npm-check-updates、http-server），`image/agent-npm-offline.txt` 的 51 个前端库（react/react-dom 19.3.1、
  vue 3.5.46、svelte、solid-js、preact、vite 及插件、tailwind 3.4.17、zustand、jotai、pinia、redux-toolkit、
  tanstack-query、axios、zod、date-fns、vitest、testing-library、jsdom、happy-dom、mui、antd、
  element-plus、framer-motion、react-hook-form…）连同依赖灌进 **npm 的离线缓存**（实测 511 MB），
  来宾里 `npm install --offline <name>@<version>` 能装出自己的 `node_modules`。实际版本写进
  `/etc/agent-npm-packages.txt` 与 `/etc/agent-npm-offline.txt`。
- **`typescript` 从 apk 清单移到 npm**：apk 的是 5.9.2，npm 上 7.0.2（原生移植版，`tsc --version` 实测
  7.0.2）。同时把 `ts-node` 换成 `tsx`（TS 7 下实测可用）。
- **默认工作盘 16 → 24 GiB**（内置默认、生成的 `agent-vm.ini`、`image/build-template.sh` 三处一致）：
  新模板实测 `guest_fs_used_bytes` = **12.49 GiB**，工作盘首次启动再加 2 GiB swapfile → 已用 14.49 GiB，
  120% 门禁要求 **17.39 GiB > 16 GiB**，也就是 16 GiB 下这张镜像开不起来。逻辑容量不预占实际磁盘
  （raw 稀疏文件），所以代价只是数字。理由与被否决的方案见 `docs/adr/0006`，0003 标为被取代。
  **升级注意**：旧 `agent-vm.ini` 里的 `disk_size_gib = 16` 配新模板会被拒绝（并清理半成品盘），
  删掉 ini 重新生成或把它改成 24 即可，见 `docs/TROUBLESHOOTING.md`。
- **门禁扩展**：`image/check-packages.py` 现在解析三份清单（apk 索引 + 两份 npm 清单按
  `name@version` 的 tarball URL 逐个 HEAD，带重试），并修正 scoped 包名的切分。
  `docs/adr/0002` 更正一条：`yq` 其实有（`yq-go`），本轮已装；同时记下 `vite` 8 / `next` / `electron`
  在 riscv64 上没有原生绑定的实测边界（前端栈因此钉在 vite 7 + plugin-react 5.2.0）。
- **新验证**：`test/ecology-check.sh` + `test/ecology-guest.sh` 在真实来宾里逐项跑：Python 导入与出图、
  poetry/mypy/black/sphinx 真运行、离线 venv、Node 全局 CLI 真用（eslint/prettier/vite build）、
  **离线装出一个 React+TS+Tailwind 项目并 `vite build` + `tsc --noEmit` + `vitest run`**、
  cargo 工具与离线 `cargo build`/`nextest`、Go 的 `golangci-lint`/`gotestsum`、Ruby/PHP/Lua/Perl 的
  require 与测试框架、Java 编译运行、C/C++23/Fortran 与 CMake/meson 真构建、两条交叉链、
  数据服务与容器二进制。

已知边界与下一轮要做的：

- **离线修复要带标志**：`apk fix --no-network --allow-untrusted <包>` 才真的修得回来（本地索引没签名）。
  下一轮改镜像时顺手在构建期签名：生成密钥对 → `abuild-sign` → 公钥装进 `/etc/apk/keys`，这样文档里就能写不加标志的形式。
- **`apk fix` 只有清单里那些包**：它不是"离线装新包"。同理 `pip`/`cargo`/`go`/`maven`/`gems`/CPAN 的依赖缓存没有预置，
  需要就带 wheel/vendor/`GOMODCACHE` 进来（见 `docs/OPERATIONS.md` §4.4）。
- **真实 Win7 SP1 的交互仍未验证**（本机是 Windows 10/11 + WSL2 构建链）。

## 0.3.1 — 2026-11-30

目标是同一件事：让这台虚拟机更像一台普通 Linux 主机。全部改动都不增加常驻进程。

- **来宾网络能力补齐（内核）**：`TUN`、`BRIDGE`、`VETH`、`WIREGUARD`、`NF_TABLES`（inet/ipv4/ipv6/arp 家族与 `NFT_*`）、`NF_CONNTRACK`/`NF_NAT`/`NF_NAT_MASQUERADE`、`IP_NF_IPTABLES`/`IP6_NF_IPTABLES` 全部改成 **built-in**。原因是一条实测事实，不是猜测：这些原本是 `=m`，而镜像里没有 `/lib/modules`，所以它们等于不存在——来宾里表现为 `ip tuntap add` 报 `open: No such file or directory`。
- **`iptables -t nat` 的 MASQUERADE（真实缺口）**：补测时发现来宾的 `iptables` 是 v1.8.13 的 **nf_tables 后端**，`iptables -t nat -A POSTROUTING -j MASQUERADE` 失败并报 `Extension MASQUERADE revision 0 not supported, missing kernel module?`。`NFT_MASQ`/`NF_NAT_MASQUERADE` 都已 built-in，缺的是 nft 兼容层要的 xt 目标：现在打开 `NETFILTER_XT_TARGET_MASQUERADE`、`NETFILTER_XT_NAT`，以及容器/防火墙规则常用的 `xt_LOG/CONNTRACK/MULTIPORT/ADDRTYPE/STATISTIC/COMMENT`。之前写的 `IP_NF_TARGET_MASQUERADE` 在 6.18 里已经不是这个符号了，静默无效——这类"设了但内核里没有"的情况由 `docs/SUPPLY_CHAIN.md` 的新检查项兜住。
- **预置包**：`nftables`、`iptables`、`wireguard-tools`、`ethtool`（`image/check-packages.py` 对 248 个名字全部解析通过）。已安装内容 1340 个包。
- **swap**：工作盘首次启动时创建并启用 2 GiB swapfile（`guest/agent-firstboot`），**每次启动都启用**；`AGENT_SWAP_MIB` 调大小或设 `0` 关闭；`/etc/fstab` 条目写在真正生成 fstab 的地方（`image/build-template.sh`）。第一版做在 provisioning 里，被随后的 fstab 重写丢掉：文件在、`/proc/swaps` 空——这条现在由"第二次启动同一张盘必须仍能看到 swap"的实测覆盖。
- **两项性能设置**（`docs/OPERATIONS.md` §1.2、`docs/ARCHITECTURE.md` §9）：`jit_cache_mib`（默认从硬编码的 16 MiB 改为 32 MiB，可填 `0` 用上游默认，上限 1024）与 `disk_writeback`（默认 `false`）。实测同一个 1200 函数的 C 负载：16 MiB **214,957 ms** → 32 MiB **89,177 ms（2.4×）** → 64 MiB 83,462 ms（再多 7%）；磁盘 384 MiB+`fsync` write-through 1,921 ms vs writeback 1,613 ms（-16%），所以 writeback 只做开关不改默认。
- **文档与检查**：`docs/SUPPLY_CHAIN.md` 的内核检查清单加上这些开关并说明"写成 `m` 等于不存在"；`docs/ARCHITECTURE.md` 新增 §9 说明一个 vCPU 就是一条宿主线程（`rvvm/src/cpu/riscv_hart.c`）以及两处开关的代价。

实测数据、模板哈希与仍未验证的部分见 `docs/VERIFICATION.md` 的 0.3.1 一节。

已知限制（本轮实测到、未归因）：在来宾里安装 NAT masquerade 规则时，**承载这条命令的那条 SSH 连接**有时会
被打断（命令停住，或 `Connection closed by remote host`）；规则本身装上了也能读回，来宾之后的连通性与新连接
都正常。今天 4 次里出现 2 次，`nft` 与 `iptables` 两条路径都会。细节、复现数据和规避办法见
`docs/VERIFICATION.md`（"一次追因"一节）与 `docs/TROUBLESHOOTING.md`。

## 0.3.0 — 2026-11-29

面向完全断网的 Win7 部署机：来宾工具链一次装全，运行期不再需要任何网络安装。

- `image/agent-dev-packages.txt` 扩到 228 条，解析后安装 1273 个包 / 4.47 GiB：C/C++/Fortran、Rust、Go、Python、Node、Ruby、PHP、Java 21+Maven+Gradle、Lua/Tcl/Perl/Pike，常用库 `-dev`，PostgreSQL/PostGIS/MariaDB/Redis/Memcached/SQLite/nginx/apache2（安装但不 enable），编辑器与诊断工具，以及 git-lfs/subversion/mercurial/cvs。
- 生态兼容层，全部不新增常驻进程：`gcompat`（预编译 glibc 二进制）、`podman`/`buildah`/`skopeo`/`crun`/`passt`（可 `podman load` 离线镜像）、`debootstrap`+`dpkg`（来宾内构建 Debian chroot）、`qemu` 跨架构模拟。
- 修正已在 Alpine 3.24 失效的包名：`clang`→`clang22`、`clippy`→`rust-clippy`；旧清单在 3.24 上 `apk add` 会直接失败。
- 新增 `image/check-packages.py`，core 门禁按官方 riscv64 索引解析清单，包名错误不再拖到模板构建时暴露。
- `provision-agent-dev.sh` 支持 `AGENT_APK_OFFLINE_CACHE=1`，把已装包与本地索引存进 `/opt/agent-apk-cache`，离线可 `apk fix`；`build-template.sh` 保留该本地仓库。
- `agent` 账户补 `subuid`/`subgid` 区间，rootless 容器开箱可用；删除遗留的 `/workspace` 目录，`reset` 错误提示不再提 `/workspace`。
- `image/build-template.sh` 接受已记录包清单的 rootfs，不再只认 `/etc/alpine-release`。
- 新增 Windows 交叉编译能力：`image/build-mingw-chroot.sh` 在构建期生成 Debian trixie riscv64 chroot 并安装 mingw-w64 交叉链（Alpine 3.24/edge 的 riscv64 仓库没有 mingw-w64），`build-template.sh` 随模板装入 CMake 工具链文件与 `guest/win7-check` 导入审计脚本。
- 新增 `docs/WIN7-COMPAT.md`：Windows 7 的三条硬约束（运行时、API 可见性、导入表审计）、各语言可行性（C/C++ 可行、Rust 需 nightly + win7 target、Go ≥1.21 只支持 Win10+、.NET 无 riscv64 包），以及 VC-LTL5 / YY-Thunks 的取舍（实测后修正）：VC-LTL5 需要 MSVC 工具链，而 MinGW 产物本来就只链 `msvcrt.dll`，不需要它；YY-Thunks 的 `.obj` 是 MSVC 生成的，链进 mingw 的 GNU ld 会因 MSVC RTTI 符号失败，因此默认不内置（保留 `YY_THUNKS` 开关）。chroot 默认只带 64 位目标（`MINGW_I686=1` 可选 32 位）。
- 默认工作盘／模板容量 8 GiB → 16 GiB（`agent-vm.ini`、内置默认值与 `build-template.sh` 同步）。预置内容实测约 4.5 GiB，8 GiB 只剩约 3.5 GiB 工作区；容量是 raw 稀疏文件，不预占实际磁盘。
- 修复 `build-template.sh` 的文件系统尺寸推导：ext4 按 `DISK_GIB*1024-1 MiB` 建立，而 sfdisk 实际创建的分区还要给备份 GPT 留出空间，差 1 MiB 导致来宾内核 `EXT4-fs: bad geometry` 直接 panic。现在读回真实分区起点与扇区数。
- 模板写入标准 `/etc/network/interfaces`（lo + eth0 DHCP）。此前 `networking` 服务因缺文件失败，来宾没有地址；控制通道是宿主向来宾发起的，没有 DHCP 就没有 IP，`start` 会在 120 秒验证后失败。
- 真正原因：Alpine 的 `gptfdisk` 包只装 `gdisk`/`cgdisk`/`fixparts`，**没有 `sgdisk`**，而 `agent-growdisk` 调的正是 `sgdisk -e`。改为用 util-linux 的 `sfdisk` 重放分区表（保留 disk/partition UUID，把备份 GPT 移到新末尾），并用 `blockdev --getsz` 与 `last-lba` 校验结果——因为根分区占用时 `BLKRRPART` 必然失败，不能只看退出码。
- 预置清单补 `e2fsprogs-extra`：Alpine 3.24 把 `resize2fs` 放在这个包里，而 `e2fsprogs` 里没有。真实启动证明没有它 `agent-growdisk` 会在 growpart 之后失败，磁盘扩容等于不可用。
- 已知偏差：`--console stdio` 把 stdin 接到从固件开始的串口上，U-Boot 的 autoboot 会被输入打断并把命令当 U-Boot 命令解析。用串口做自动救援要等 Linux 起来后再输入，文档需说明。
- Windows 路径回归：`Settings::portable_path` 在 `strip_prefix` 失败时用组件重拼路径，而 `current_exe()` 在 Windows 上返回 verbatim 形式（`\?\D:\...`），于是把 `D:/\/Code/...` 这种损坏值写进 `agent-vm.ini`，之后不带参数的 `ports`/`health`/`stop` 全部失败。现在只在该前缀下才转相对路径，否则原样保留；补了单元测试。
- 改变宿主端口冲突的处理：不再停止来宾侧的服务。之前一旦宿主 22 被占用，来宾 sshd 会被停掉，端口此后再也无法发布，等于把进入虚拟机的唯一入口永久关掉；Windows 上这还会被上一个 VM 的 TIME_WAIT 触发。现在只记录冲突并持续重试绑定，`ports` 显示 `host-port-conflict-retrying`，腾出端口后自动接上。
- `stop` 的等待预算 300s → 600s：实测装载完整预置工具链的来宾在 12 核宿主上关机约 3 分钟（`reboot: Power down` 出现在 t=276s），真实 Win7 更慢。
- 修复优雅关机：`guest/agent-control` 之前执行 `sh -c "sync; poweroff"`，而 busybox 的 `poweroff` 在 `/sbin`（不在该服务的 PATH 里），`check=False` 又把失败吞掉，于是 `agent-vm stop` 只会等超时、来宾毫无动静。改为绝对路径 `/sbin/poweroff` 并把失败写进串口日志；宿主侧 `stop` 的等待预算 60s → 300s（模拟硬件上完整关机更久），超时信息改为提示可查 `health` 或强杀。⚠️ 这条当时并没有真的让 `stop` 生效：同一个分支里还有 `stream.flush()`（socket 没有该方法），请求在应答后就中止了；真正的修复在下面的增补里。
- `ports` 在没有任何已发布服务时不再报 “read ports status …: No such file”：状态文件缺失按空列表处理（来宾还没枚举过 socket 是正常状态），并补了单元测试。
- `provision-agent-dev.sh` 的架构校验改为读取 rootfs 的 `/etc/apk/arch`，不再要求构建主机本身是 riscv64：同一份 rootfs 在真实构建来宾或 qemu-user chroot 里都能安全构建。
- core 门禁在非 Linux 主机的可运行性修复（见 ee48c74）。

实测：解析 1273 包 / 4578 MiB，rootfs 实际占用 4.7 GiB、86,136 文件（离线缓存另占 1.7 GiB），16 GiB 模板文件按稀疏方式只占约 6.4 GiB。端到端数据见 `docs/VERIFICATION.md`。

### 0.3.0 增补（2026-11-30）：把"断网开发主机"真正补全

- 内核从 6.18.62 升到 6.18.65（同一 LTS 线的最新点版本，SHA 与 `docs/SUPPLY_CHAIN.md` 同步）；`scripts/build-kernel.sh` 支持 `AGENT_LINUX_MIRROR`，下载一律按 SHA-256 校验，主机只是偏好。
- 预置清单补上 `qemu-x86_64`（用户态 x86_64 模拟）：交叉编译出来的 x86_64 程序可以直接在来宾里自检。
- 预置清单补上缺的调试与分析能力：`gdb`、`lldb`、`valgrind`、`bpftrace`、`cppcheck`、`bear`、`doxygen`、`graphviz`、`cloc`；`php83`→`php84`（Alpine 3.24 把 CLI 放进 `php84` 包里，没有 `php84-cli`）；数据栈补 `R`/`R-mathlib`/`gnuplot`/`py3-pandas`；`rustup` 装进镜像。全部只安装、不 enable，没有新增常驻进程。
- 修复 Windows 交叉链在来宾里根本不可用的问题：chroot 里是 glibc 程序，来宾是 musl，旧的 `/usr/local/bin` 软链接无法 exec。现在由 `guest/chroot-tool` 按 `$0` 包装、`guest/agent-chroot-prepare` 把宿主目录以同一路径 bind 进 chroot，`guest/agent-cross` 直接进 chroot。chroot 只留交叉编译器，构建系统用来宾原生的 make/cmake/ninja。
- 新增 x86_64 Linux 交叉编译：`image/build-x86-linux-sysroot.sh` 解出 Debian 的 `*-amd64-cross` glibc sysroot（C/C++，包装命令默认 `-fuse-ld=lld -static`）与 Alpine x86_64 的 musl sysroot（只作为 Rust musl 目标的链接驱动），安装 `x86_64-linux-{gnu,musl}-gcc/g++` 包装命令与两份 CMake 工具链文件。选这条路线的原因：Alpine 3.24 与 Debian trixie 的 riscv64 归档都不提供 x86-64 的交叉 gcc；实测产物直接在任何 x86_64 Linux 上运行。
- 新增 `image/preseed-rustup.py`：构建期预置 stable 与钉住的 nightly（含 `rust-src`）、Windows 与 x86_64-Linux 目标 std，写 `/opt/cargo/config.toml`（交叉链接器），并在 `/usr/local/bin` 放 rustup 包装命令，使非登录的 `ssh host cargo ...` 也能用。预置内容记录在 `/etc/agent-rust-toolchains.txt`。
- 空间回收：根挂载现在带 `rootflags=discard`（内核命令行）＋ fstab `discard`，删除文件即把空洞归还宿主；`guest/agent-fstrim` 从"每周脚本"改成显式命令——之前的写法依赖未启用的 `crond`，永远不会执行。
- chroot 包装命令漏了一步：`chroot(1)` 换根之后，进程原来的工作目录在新根里往往没有名字，于是任何**相对路径**参数都变成 "No such file or directory"（来宾里 `cc1: fatal error: h.c`）。现在包装命令会按路径重新进入 `$PWD`（bind 挂载让两边路径一致），`agent-cross` 同样处理。这也是来宾里 MinGW 与 Rust→Windows 一开始全失败的真实原因。
- `start` 失败不再只报一个退出码：后台 `run` 的 stderr 现在写进 `<instance>.start.log`，失败信息里带上退出码含义（与 `docs/OPERATIONS.md` 的表一致）、子进程最后一行诊断和日志路径；启动成功时删除该日志。之前表现为 `background VM exited during startup with exit code: 5`，看不出其实是单实例保护在拒绝第二个 VM。
- 模板打包的可复现性做实了：`sfdisk` 每次随机生成分区 UUID，导致两次构想在第 528 字节（GPT 头 CRC）就分叉；现在与磁盘 label id 一起钉住，前 1 MiB 完全一致。剩下的差异只在 ext4 超级块的时间字段（`mkfs` 不接受钉住它们的参数，`tune2fs -T` 只改"上次检查时间"），所以模板按内容清单而非原始字节寻址；宿主 PE 实测两次构建字节一致。见 `docs/SUPPLY_CHAIN.md`。
- 明确不做：32 位 Windows 目标（`MINGW_I686=1` 可自建）、嵌入式/裸机交叉链、chroot 内的构建系统重复安装。
- 新增 `docs/CROSS-BUILD.md`（三条产出路线的用法与边界）与 `docs/adr/`（内核线、发行版、默认容量、端口冲突语义、交叉工具链分层）；`.gitattributes` 固定所有文本为 LF，避免 CRLF 脚本在 Linux 构建机上报 `Illegal option -\r`。

实测中暴露并修复的缺陷（每一条都是真的跑起来才看见的）：

- `build-mingw-chroot.sh` 要求 chroot 目录**先存在**，而它自己的用法是在 rootfs 里新建这个目录；改成创建叶子目录，同时仍然拒绝非空且不是 Debian 目标的目录。
- CMake 工具链文件指向 `/opt/debian-mingw/usr/bin/...`：那是 glibc 程序，musl 来宾执行不了。现在解析到 `/usr/local/bin` 的包装命令，cmake 在来宾本地跑，只有编译器进 chroot。
- `build-x86-linux-sysroot.sh` 四处：包版本查询的 sed 区间写坏（`unexpected ','`，表现为"仓库里没有 musl-dev"）；`-isystem` 里烘焙的是构建机路径而不是来宾路径；Debian 索引的 `Filename:` 字段取错列（差一个字符，URL 带上前导空格）；别名循环把包装命令链接到自己（`cc → cc`），产生自指符号链接。
- Rust 预置：Alpine 的 `rustup` 包只装 `rustup-init`，脚本却找 `rustup`；rust 的组件包是 rust-installer bundle，手工解包得到的是 `rustc/`、`cargo/` 并列的目录而不是工具链布局（来宾里 `rustc` 起不来）；`install.sh` 的参数是 `--prefix=`，没有 `--disable-sudo`；rustup 的记账文件（channel 与组件列表）不写，`rustup target list` 会报 "missing manifest"；让 rustup `default` 一个它不认识的目录会让它重新下载一遍；最后，shim 是指向 `/usr/bin/rustup-init` 的**只在来宾内可解析**的符号链接，构建机上 `os.path.exists` 为假，导致包装命令一个都没生成——来宾里 `cargo` 仍是发行版的 1.96（这条是在 Windows 真机上跑出来才发现的）。
- `provision-agent-dev.sh` 结尾清空 `/tmp`，所以预置脚本必须放在 `/root/`（文档里原来写的是 `/tmp`）。
- `platform::existing_ancestor`：`--disk work.img` 这种不带目录的相对路径失败并报出一个空路径。Rust 对单组件路径的 `parent()` 返回 `Some("")`，所以调用方的 `unwrap_or_else(".")` 永远不生效。两处重复实现合并成一个平台无关的函数并补了测试（Linux 真机跑出来的）。
- Win7 导入审计把 Vista/2000 就有的 API（`CreateWaitableTimerExW`、`GetSystemPowerInformation`）当成了 Win8+：CI 的 win7-pe 门禁因此拒绝了一个完全合法的 PE。审计与构建门禁现在用同一份清单。
- **`stop` 在真实 VM 上不再"应答了但什么也没发生"**：根因是来宾代理 poweroff 分支里的 `stream.flush()`——
  `stream` 是 socket，**socket 没有 flush**，AttributeError 被连接处理外层吞掉（它会把错误作为第二帧发回，
  而宿主读过第一帧就不再看了），所以请求得到 `{"ok":true}` 的应答却从来没有执行任何动作：`strace` 里
  看不到任何 `execve`/`reboot` 系统调用，串口里连线程第一行的日志都没有，`stop` 白等满 600 秒（rc=6）。
  修复分三层：去掉那句不存在的 flush；关机命令改为在**收到请求的那个连接里直接起**
  （`subprocess.Popen`，不等待，也不用 daemon 线程），日志移到动作之后并且尽力而为（控制台不排空也不能挡住关机）；
  `tests/test_guest.py` 加了一条断言"效果"而不是"应答"的回归测试（关机命令可用 `AGENT_CONTROL_POWEROFF`
  替换成桩，测试不会真关机）。同时更正早期记录：那次 `stopped=true`、220 秒的"优雅关机成功"用这份代码
  不可能发生，当时前后另有直接在来宾里执行 `/sbin/poweroff` 的调试脚本在跑，见 `docs/VERIFICATION.md`。
- **实现来宾 `reboot`**（先前记为"未修"的缺陷，本轮修好）：现在来宾里执行 `reboot` 会复位这台机器并**重新载入
  固件**，二次引导完成后控制通道与 SSH 自动接回，VM 进程与它的锁全程不变。根因不在复位信号，而在固件的加载方式：
  librvvm 的 `rvvm_reset_machine_state()` 只从 `machine->fw_file` 重读冷启动镜像，而我们此前是把内嵌固件字节
  一次性写进来宾 RAM（`fw_file` 为空），于是复位等于在第一次引导弄脏的内存上重跑固件，直接卡住、一行输出都没有。
  改法是把内嵌固件实体化成文件（exe 同目录，不行则系统临时目录）并走 `rvvm_load_firmware`，首次加载与之后每次
  复位都走同一条路径；机器释放时删除该文件。两处都不可写时退回旧的一次性 RAM 拷贝，并打印一行说明——
  那种情况下来宾 `reboot` 不会回来，`stop`/`start` 仍正常。运行期新增的这个文件写在 `docs/OPERATIONS.md` §1.1。上游把 `reboot` 也走
  `rvvm_reset_machine(machine, true)`，而 `rvvm_run_eventloop()` 的约定是"任何机器 paused/powered off 就返回"——
  我们的宿主没有"返回后重新进入事件循环"的逻辑，且异常终止说明更可能是复位路径里某个设备崩了。
  现在可用路径是 `agent-vm stop` 再 `agent-vm start`（实测正常）。README / OPERATIONS / ARCHITECTURE /
  AGENTS 原则 13 里"reboot 原生复位并自动重连"的说法已全部按实测更正；两条修复方向记在
  `docs/VERIFICATION.md`。
- **一次假的"reboot 通过"被澄清**：早前某条 stability 日志写着 `reboot: 7s boot_id A -> B`，看起来复位成功——
  7 秒不够走完一次关机加引导，那是**另一条并发链的 VM** 占着宿主 22 端口在应答。这也说明为什么阶段脚本
  现在会先确认 `ports` 里 22 真的 `published` 再连 SSH。
- **不带 `--console-log` 的 `start` 在空目录里就能用**：默认串口日志是 `logs/serial.log`，而新工作目录里没有
  `logs/`，shim 打不开文件，用户只看到 `agent-vm[Backend]: file serial initialization failed`
  （`start` 报 rc=7），既没说路径也没说原因——CLI 矩阵正好踩到。现在 `RunConfig::prepare_console_log` 会在
  使用文件控制台模式时创建父目录，后端错误也会带上具体路径，并补了单元测试（嵌套目录被创建、日志文件本身
  不动、stdio 模式不创建）。顺带暴露：`check-core.sh` 只编 no-default-features，`engine` 里的类型错误要等到
  完整构建才发现——`backend()` 收 `&str`，`format!` 的结果要取引用。
- **`--instance-file` 之前会被忽略**（CLI 矩阵的 9b 段发现的真实缺陷）：`--disk` 是在解析循环**之后**应用的，
  而 `RunConfig::set_disk` 会顺手把 `instance_file`/`ports_file` 改成按盘推导的默认值，于是
  `start --disk X --instance-file Y` 把记录写在 `X.instance.json`，随后
  `health/ports/stop --instance-file Y` 一律报"找不到文件"（rc=4），紧接着的 `start` 又撞上 Busy。
  现在显式的实例路径被保留（`instance_explicit`），两种参数顺序都有单元测试覆盖。
- **默认串口日志改成按工作盘命名**（`<disk>.serial.log`，与 `.instance.json`/`.ports.json` 同族）：之前的默认值
  `<当前目录>/logs/serial.log` 让同一目录里的多张盘共用一个文件，而 Windows 在刚停下的 VM 还没释放句柄时会拒绝
  第二次 TRUNC 打开——矩阵里表现为一个**毫不相干的盘**报 `file serial initialization failed for console log
  logs/serial.log`。`--console-log` 仍然优先，且两种参数顺序都有测试；显式路径所在目录不存在时依旧会自动创建。
  这是行为变更：升级后请在工作盘旁边找日志（`docs/OPERATIONS.md` §1 与 §1.1 已更新）。
- **`stop` 现在等到 VM 进程真的被系统回收才返回**：实例记录与磁盘锁都在进程结束**之前**释放，串口
  `.serial.log` 那时还被旧进程占着，紧跟的 `start` 会报 `file serial initialization failed`——CLI 矩阵里
  `restart same disk after stop` 就是这么失败的。第一版按"能否重新取得工作盘锁"判断，仍不够（锁先关、日志后关），
  而且自定义 `--instance-file` 的记录名推不出磁盘；现在等的是**记录的 PID 退出**（Windows 用
  `OpenProcess`+`GetExitCodeProcess`，POSIX 用 `kill(pid,0)`），上限 30 秒；等不到只打印一行提示，不改变成功语义。
  实例记录同时保存工作盘路径（`0720d82`）便于排查，旧记录没有该字段时回退到按文件名推导。
  单元测试覆盖"当前进程算活着、没用过的 id 算已退出"。
- **"刚 stop 就 start 同一张盘"真正的原因不是 OS 慢，而是我们自己的句柄**：控制台镜像线程用
  `std::fs::OpenOptions::open` 打开串口日志，Windows 上 std 只以 `FILE_SHARE_READ` 共享，
  于是这个只读句柄挡住了模拟器再以自己的方式打开同一个文件写——`start` 报
  `file serial initialization failed for console log <路径>`。改成 `CreateFileW` 以
  `FILE_SHARE_READ|WRITE|DELETE` 打开再包成 `File`（POSIX 没有强制共享模式，普通 open 即可），
  并加了一条测试证明"只读句柄不挡写"。这条修复是必要的（独立的"停盘→立刻起盘"探测从失败变成
  `attempt 1: accepted`），但**它不是矩阵里那条失败的全部原因**——同一份二进制重跑矩阵，
  `restart same disk after stop` 仍然失败（当时把它写成"真实原因"，是过早收尾，见下面两条）。
  之前几次的"等锁"、"等进程退出"、"重试打开"都是围着它打的补丁，保留下来作为防御。
- **`rvopen` 传了 `RVFILE_CREAT` 就会忽略 `RVFILE_TRUNC`**（读 librvvm `src/util/blk_io.c` 得到的事实，
  不是猜的）：我们一直同时传两个 flag，实际走的是 `OPEN_ALWAYS`，**日志从来没被截断过**。于是新一轮启动
  从偏移 0 覆盖旧日志，旧日志剩下的字节留在文件尾部——"这一轮的串口日志"里混着上一轮的内容。
  改成先 `RW|TRUNC`（`TRUNCATE_EXISTING`，真截断），只有文件不存在时才 `RW|CREAT`（`797e806`）。
- **打不开日志不再让 `start` 失败，并且会把 OS 错误码说出来**：有界重试（10 秒）之后仍打不开，
  就把这一轮写到 `<请求路径>.<pid>` 并在宿主诊断输出里说明写到哪；两者都失败才报
  `file serial initialization failed`，此时带 `OS error <n>`。RVVM 自己只对 `ERROR_SHARING_VIOLATION`
  说话，其它错误一律沉默——所以矩阵里那条失败连续三轮看起来都像"句柄没释放"，而我们无法证实。
  加了错误码之后先做的是**证伪**：独立探测里 `stop` 之后系统对那个文件的每种打开方式都返回 OK
  （`build-wsl/probe-open.ps1` 逐个试 `Open/Truncate/Append` × `None/Read/Write/ReadWrite/Delete`），
  说明那一刻并没有句柄挡着。现在的行为不依赖"是谁挡着"：诊断落点永远不能决定 VM 能不能启动（`e2180d0`）。
- **`start --ephemeral` 在真实主机上几乎必然超时**（矩阵 9d 段暴露，不是偶发）：子进程在引导**之前**要把整张
  工作盘克隆成 `<disk>.ephemeral-<pid>`，实测 16 GiB 用掉 2 分钟——单这一步就吃光了 120 秒的启动验证预算，
  于是完全健康来宾被报成 `Timeout`（rc=6），串口日志里它其实已经引导到内核。现在**需要现场准备盘的启动给
  600 秒**（`--ephemeral`，或工作盘还不存在），已有工作盘的普通启动仍是 120 秒——坏掉的 VM 还是要快。
- **同一条超时路径会在盘边留下 16 GiB 的孤儿副本和它的 `.lock`**：父进程 `child.kill()` 之后，子进程自己的
  RAII 清理不会运行，而文档明确告诉用户锁文件不要手工删。现在父进程按子进程使用的同一个命名把副本和锁删掉
  （命名收在 `config::ephemeral_path`，两侧共用一个来源），单元测试覆盖"两者都消失、请求的工作盘本身不动"
  （`ad5202a`）。`docs/OPERATIONS.md` 里补了 `--ephemeral` 的真实成本：准备时间与工作盘的实际占用成正比。
- **VM 进程在来宾关机后自己结束**：Windows 上实测一个已经 `reboot: Power down` 的来宾会留下宿主进程——实例记录已删、常驻约 12 MB、一个线程占满一个核，`taskkill /F` 与 `Stop-Process -Force` 都结束不了它（返回"没有此进程的实例正在运行"），而它仍占着磁盘锁与全局锁，于是下一次 `start` 报 Busy（退出码 5）。`run` 路径现在在释放虚拟机之后调用 `platform::terminate_self` 直接向操作系统结束进程（Unix 仍走普通退出）。见 `docs/TROUBLESHOOTING.md`。



## 0.2.0 — 2026-11-29

纯虚拟机架构改造，命令行不兼容 0.1.0 的 Agent 管理接口。

- 删除自定义 `exec`、`task-*`、`import/export`、`agent-task` 和 tar 文件协议。
- 日常使用原生 SSH、SFTP、SCP、Xshell、Xftp；root 使用 Linux 原生权限，无 `/workspace` 限制。
- 删除宿主 libssh2/mbedTLS、管理密钥、主机指纹和 TOFU 配置。
- 删除 `isolated` 出口封闭补丁，默认用户态 NAT 主动联网，无桥接或宿主 TAP 驱动。
- 自动发现来宾 TCP/UDP 服务，同 IPv4 地址和端口发布，包括来宾 loopback 服务。
- 宿主端口冲突只停止目标来宾服务并记录状态，VM 和其他服务继续运行。
- 新增 `start`、`stop`、`ports`，支持 `--memory-mib`、`--cpus` 和自定义模板磁盘大小。
- 新增 exe 同目录 `agent-vm.ini`，默认双核/2 GiB；无启动路径不启动，已有 disk 优先，只有 image 时自动创建并回写 disk。
- 硬件优先级为命令行 > 配置 > 内置默认值，不在工作盘写入隐藏硬件元数据；新模板使用 GPT，旧 MBR 兼容。
- 无参数 WSL 式 root SSH 控制台、已有实例直接附加、新镜像串口日志可见；关闭窗口不关闭后台 VM，支持原生 poweroff/reboot。
- 全局单实例锁、真实控制通道验证、陈旧实例恢复；强杀恢复依赖同步磁盘与 ext4 journal，不承诺未落盘数据。
- 启动前按 MBR/GPT 实际分区读取 ext4 已用块，拒绝低于 raw／文件系统大小或已用空间 120% 的配置；失败新盘自动清理。
- UDP 转发客户端映射支持主动关闭与空闲回收；Win7 配置／端口状态采用原子替换。
- 模板提供仓库内包名清单和实际版本清单，SSH 密钥／密码哈希可选。
- 修复 RVVM 静态库漏掉 `elf_load`、最终程序出现 `bin_objcopy` 未定义的问题。
- 发布工作流改为手动触发，推送 main 不自动发布未经真实 Win7 验证的产物。

## 0.1.0 — 2026-11-29

初始工程验收版：Rust 控制面、静态 RVVM、稀疏盘与 TRIM、状态化隔离网络、静态 libssh2、结构化任务和自定义导入导出。

真实 Win7 SP1、真实 NTFS TRIM 和长期稳定性仍需目标环境验收。
