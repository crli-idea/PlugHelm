# 公开协议

PlugHelm 由 Manager、共享 Runtime 和原生 App 组成。Core 只提供通用发现、生命周期和路由，不包含具体 App 名单、业务字段或业务分支。

Manager 和 Runtime 只从 data/plugin.yml 读取本地树。启动操作 1 的载荷是以一个 NUL 分隔的两个 UTF-8 绝对路径：数据目录、程序目录。清单声明 ID、名称、版本、平台、CPU 架构、ABI、入口文件、resident 模式和动作；含 entry 的可运行节点必须显式声明 platform、arch 和 abi，纯组节点不声明运行目标。当前系统和架构不匹配的节点标为 unsupported，不能启动或安装。provides、queries、context 和 metadata 是可选公开声明。重复 ID 的候选全部标为 duplicate。

无参数启动或 `--run` 启动所有有效 App 并常驻，`--stdio` 用于标准输入输出控制。Windows 下无参数且标准输入和输出同时为管道时，沿用控制模式，支持管道客户端。Manager 不加载 DLL；Runtime 重新读取清单和入口文件，确认路径仍在 App 目录内、平台和 ABI 匹配，再查找 plughelm_v1。文件缺失、清单无效、平台不符或声明已变化时拒绝本次加载并返回具体状态。

标准输入输出使用 12 字节 PH v1 头、操作号、序号和 UTF-8 负载，单帧最多 65536 字节。App v1 入口为 int32_t plughelm_v1(uint32_t op, const uint8_t *data, size_t size)。

普通动作使用 id/action。公开能力使用 @capability.name；唯一提供者直接调用，没有提供者返回 unavailable，多个提供者返回 ambiguous。查询只能读取数据，不能修改其他 App 的配置。

LIST 的 groups 按从外到内的顺序列出 [目录名, 显示名]，folder 是最后一级应用目录名，与 ID 无需相同。两者只含相对路径分量，不能用显示名或 ID 推测安装目录。非 ready 项不提供动作。状态和退出期限见[生命周期](lifecycle.md)。

v1 实例回调 12（停止）、13（启动）以目标 ID 为参数。成功返回 0，目标忙返回 -3，清理失败或对隔离目标重新启停返回 -8。收到失败时不能按卸载成功处理。使用通用样例独立运行 core/test/lifecycle.py、native.py 和 context.py 验证，参数为 Core 发布构建目录。

实例可通过只读回调 14（SESSION_INFO，空负载）获取本次会话的 JSON 描述：manager 和 runtime 是进程 ID，executable 是 Manager 的实际路径，standalone 表示是否为独立常驻会话，lease 是程序目录下的会话锁文件名。字段由 Runtime 提供，调用者不得通过父子进程关系、命令行或硬编码文件名推断。进程 ID 只用于在会话存活时获取句柄，退出后不能按旧 ID 重新打开进程。此回调不提供进程控制操作。

## 分发

发行信息见 [应用树](collections.md)。Manager 的 --commit-tree 从标准输入接收 JSON {expected, next} 两个清单文本，比较原文、校验新树并原子提交。普通插件不写平台清单。

发行端从 [plugin.yml 组合树](collections.md) 生成 Release 附件 plugin.yml。该清单记录每个最终 ZIP 的 SHA-256，下载方在解压前核对。Core 不读取发行总清单，不计算发行摘要。
