# 共享原生运行器

> 历史资料：仅记录 Base v2，示例依赖的旧实现已移除。请勿用于当前构建或验收。见[现行规范](../../README.md)。

Base v2 可以将多个互信模块交给同一个外部运行器。每个实例使用一个工作线程，不再单独启动进程。管理器不加载业务模块，也不依赖运行器构建。运行器仅在第一个获准实例启动时创建，最后一个实例结束后退出。

## 使用条件

- 仅适合用户允许共用地址空间、能协作清理和卸载的模块。原生代码之间没有内存隔离。需要强制独立回收、进程独享资源或本机管理权限时使用 `process`。互不信任的代码不应共用运行器。
- 用户在 `serve [--local]` 或 `daemon` 后显式传入 `--share RUNNER ID,ID,...`，每个管理会话一个运行器池，最多 64 个 ID。路径由用户提供，不从插件清单取。名单不包含通配符，不自动启用插件，也不代替业务授权。界面分组不会改变名单。
- 包内 `plugin.yml` 选择 `runtime: shared`，不带启动参数。未列入名单或没指定运行器时，启动返回 `sharing_not_authorized`。仅修改 EXE 的清单不能将其变为模块。原有清单省略 runtime 即使用独占进程。
- 独立用户管理入口不能授权给共享模块或运行器。跨插件请求仍使用每个实例自己的 `uses` 和 `grants`。共享运行器不代理网络、文件、窗口或业务数据流。

示例：在独立数据根下放置两个不同 ID 的插件包。以下为 Windows 的第一个包，第二个改用 `id: beta` 和自己的模块。Linux 使用 `platforms: [linux]` 和对应的 SO 文件名。

```yaml
id: alpha
name: Alpha
version: 1.0.0
protocol: 2
platforms: [windows]
runtime: shared
mode: demand
entry: sample.dll
commands:
  echo: 1
```

```powershell
.\target\release\plughelm.exe --root .\sandbox serve --share .\target\release\plughelm-native.exe alpha,beta
```

启用、启动和调用操作见 [Base 示例](base.md#如何接入)。查询两个插件的 status，可看到相同的 pid 和不同的 instance。停止一个实例后，另一个实例仍可用。

## 传输契约

沿用[协议 v2](protocol.md#协议-v2)的握手、验证、启动、重载、命令、反向调用与停止。管理器和运行器之间只有标准输入输出的 UTF-8 JSON 行，无私有控制端口。

1. 管理器先发 `{"attach":"实例号","entry":"包内入口的绝对路径"}`，随后发普通 v2 帧。运行器为本次实例创建独立队列，按 instance 交付；stop 后关闭该队列输入。取消或异常清理使用 `{"detach":"实例号"}` 关闭输入，不等于卸载成功。
2. 运行器发 `["实例号",v2对象]`。外层实例号来自运行器分配的回调上下文，模块只能提交内层对象，内部 instance 必须匹配。管理器按运行器代次和外层实例号选择通道，再按原有 v2 协议验证实例、编号、能力和授权。内层仍受 65536 字节含换行限制，外层最多另加 128 字节。
3. 模块入口返回并尝试卸载后，运行器发送 `["实例号",true]` 或 `["实例号",false]`，分别表示成功或异常。正常停止须同时收到模块的 stopped 确认与成功卸载信号。最后一个实例还须等待运行器退出。挂起时报告清理失败，不为回收一个模块杀掉仍在工作的同伴。
4. 运行器异常退出时，关联实例报告 `runner_exit`，该代通道全部失效。新运行器不复用旧实例标识。已交付的业务流按流契约（旧版 capabilities.md#授权数据流）由两端复核和关闭。

## 原生入口

`manager/runners/native/src/module.rs`只加载与其平台和位数匹配的库。模块导出以下 C ABI 符号，C++ 须使用 C 链接。可直接参考`manager/test/native/src/lib.rs`。

```c
#include <stddef.h>
#include <stdint.h>
typedef size_t (*ph_read)(void *ctx, uint8_t *out, size_t capacity);
typedef int32_t (*ph_write)(void *ctx, const uint8_t *data, size_t length);
int32_t plughelm_v2(void *ctx, ph_read receive, ph_write send);
```

- 回调仅在入口线程、入口返回前同步使用，ctx 不得替换、跨实例传递或留存。模块自备缓冲区，单次读写一个 UTF-8 JSON 对象，不含换行或终止符。receive 要求容量至少 65536，阻塞到收到帧，返回字节数；0 表示关闭或失败。send 成功返回 0，失败后停止收发并清理。
- 不读写进程标准流，不修改当前目录或其他进程全局设置。模块自行停止任务、撤销回调并回收子线程，成功返回 0。禁止异常跨 ABI 传播。无法满足这些条件的模块必须使用独占进程。
- 运行器独立使用 serde_json 和平台加载接口（Windows 的 windows-sys、Linux 的 libc）。这些依赖不加入管理器构建图。

## 独立验证

在仓库根目录执行，Linux 三条构建命令均追加 `--target-dir target/linux`，测试用 `python3` 和 `target/linux/release`。测试使用临时数据根，样例会故意结束测试运行器。

```powershell
cargo build --locked --release --manifest-path manager/Cargo.toml
cargo build --locked --release --manifest-path manager/runners/native/Cargo.toml
cargo build --locked --release --manifest-path manager/test/native/Cargo.toml
python -B manager/test/shared.py target/release
python -B manager/test/shared_cost.py target/release
```

2026-12-29，Windows x64 GNU 与 WSL Ubuntu 22.04 x86_64，Rust 1.101.0，Release。通用样例通过双实例共用 PID、独立进程对照、一次任务、未授权拒绝、配置隔离、授权与撤销、同伴调用期间替换模块、超时与迟到响应、错误实例号、运行器崩溃和重启。原进程回归与本机授权测试通过。两平台另取 manager/src 及 Cargo 清单和锁文件，在新目录独立构建、查询空列表和退出成功。

同一份样例分别构建成独立程序与动态库。启动耗时从首个 start 到最后一个就绪，依次启动；每个实例执行一次 echo 后预热 0.5 秒，每 0.1 秒采样一次，共 10 次，按 PID 去重，含管理器。Windows 使用专用工作集，Linux 使用 smaps_rollup 的 Private_Clean + Private_Dirty。下表为一次本地对照，不代表实际业务发行组合的 A20 验收。

| 平台 | 样例数 | 独占 / 共享总进程数 | 空闲合计最大值（字节，独占 / 共享） | 启动（毫秒，独占 / 共享） |
| --- | ---: | --- | --- | --- |
| Windows | 1 | 2 / 2 | 1,306,624 / 1,437,696 | 63.13 / 50.78 |
| Windows | 8 | 9 / 2 | 5,427,200 / 2,637,824 | 682.18 / 501.14 |
| WSL Linux | 1 | 2 / 2 | 2,342,912 / 2,981,888 | 14.44 / 16.57 |
| WSL Linux | 8 | 9 / 2 | 6,479,872 / 6,094,848 | 80.35 / 91.18 |
