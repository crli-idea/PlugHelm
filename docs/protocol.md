# 公开协议

PlugHelm 由 Manager、共享 Runtime 和原生 App 组成。Core 只提供通用发现、生命周期和路由，不包含具体 App 名单、业务字段或业务分支。

Manager 扫描 plugins/，读取 group.yml 和 app/plugin.yml。清单声明 ID、名称、版本、平台、ABI、入口文件、resident 模式和动作；provides、queries、context 和 metadata 是可选公开声明。重复 ID 的候选全部标为 duplicate。

无参数启动或 `--run` 启动所有有效 App 并常驻，`--stdio` 用于标准输入输出控制。Windows 下无参数且标准输入和输出同时为管道时，沿用控制模式，确保已发布的管道客户端可以完成升级探测。Manager 不加载 DLL；Runtime 重新读取清单和入口文件，确认路径仍在 App 目录内、平台和 ABI 匹配，再查找 plughelm_v1。文件缺失、清单无效、平台不符或声明已变化时拒绝本次加载并返回具体状态。

标准输入输出使用 12 字节 PH v1 头、操作号、序号和 UTF-8 负载，单帧最多 65536 字节。App v1 入口为 int32_t plughelm_v1(uint32_t op, const uint8_t *data, size_t size)。

普通动作使用 id/action。公开能力使用 @capability.name；唯一提供者直接调用，没有提供者返回 unavailable，多个提供者返回 ambiguous。查询只能读取数据，不能修改其他 App 的配置。

LIST 的 groups 按从外到内的顺序列出 [目录名, 显示名]，folder 是最后一级应用目录名，与 ID 无需相同。两者只含相对路径分量，不能用显示名或 ID 推测安装目录。非 ready 项不提供动作。状态和退出期限见[生命周期](lifecycle.md)。

v1 实例回调 12（停止）、13（启动）以目标 ID 为参数。成功返回 0，目标忙返回 -3，清理失败或对隔离目标重新启停返回 -8。收到失败时不能按卸载成功处理。使用通用样例独立运行 core/test/lifecycle.py、native.py 和 context.py 验证，参数为 Core 发布构建目录。

实例可通过只读回调 14（SESSION_INFO，空负载）获取本次会话的 JSON 描述：manager 和 runtime 是进程 ID，standalone 表示是否为独立常驻会话，lease 是程序目录下的会话锁文件名。字段由 Runtime 提供，调用者不得通过父子进程关系、命令行或硬编码文件名推断。进程 ID 只用于在会话存活时获取句柄，退出后不能按旧 ID 重新打开进程。此回调不提供进程控制操作。

## 分发和更新

插件包只需要 plugin.yml、入口库和资源。metadata 可以写 distribution.source: github:owner/repository，以及可选的 distribution.asset。Core 只透传这些字段，不访问网络。

update App 通过 LIST 读取来源字段，列出候选版本；先下载到临时目录，校验索引、ZIP 内的 ID、平台、ABI 和 release.json 中的文件 SHA-256，再停止目标 App 并替换 app/ 目录，保留 config.yml、data/ 和日志，失败时恢复备份。Core 和正在运行的 update 可合并为一次重启，使用同一个短生命周期助手。发行元数据由打包脚本生成，Core 不读取该元数据。

默认临时目录是 update 插件目录下的 temp。helper 只处理更新计划记录的进程和路径，不按进程名杀进程，也不强制卸载单个 DLL。插件停止失败时，只有用户明确选择强制恢复，才允许终止本次会话的整个 Manager/Runtime；替换后必须验证启动，否则回滚。

update 的 install、update 和 uninstall 动作打开相应页面，由用户选择目标。install 从仓库 Release 的 index.json 发现插件，不要求手工输入下载地址；uninstall 删除插件程序目录，保留插件数据和配置。Core 不实现这些动作。
