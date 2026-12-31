# 公开协议

PlugHelm 由 Manager、共享 Runtime 和原生 App 组成。Core 只提供通用发现、生命周期和路由，不包含具体 App 名单、业务字段或业务分支。

Manager 扫描 plugins/，读取 group.yml 和 app/plugin.yml。清单声明 ID、名称、版本、平台、ABI、入口文件、resident 模式和动作；provides、queries、context 和 metadata 是可选公开声明。重复 ID 的候选全部标为 duplicate。

--run 启动所有有效 App。Manager 不加载 DLL；Runtime 重新读取清单和入口文件，确认路径仍在 App 目录内、平台和 ABI 匹配，再查找 plughelm_v1。文件缺失、清单无效、平台不符或声明已变化时拒绝本次加载并返回具体状态。

标准输入输出使用 12 字节 PH v1 头、操作号、序号和 UTF-8 负载，单帧最多 65536 字节。App v1 入口为 int32_t plughelm_v1(uint32_t op, const uint8_t *data, size_t size)。

普通动作使用 id/action。公开能力使用 @capability.name；唯一提供者直接调用，没有提供者返回 unavailable，多个提供者返回 ambiguous。查询只能读取数据，不能修改其他 App 的配置。

## 分发和未来更新

插件包只需要 plugin.yml、入口库和资源。metadata 可以写 distribution.source: github:owner/repository，以及可选的 distribution.asset。Core 只透传这些字段，不访问网络。

未来的 update App 应扫描来源字段，列出候选版本；停止目标 App 后下载到临时目录，校验 ZIP 内的 ID、平台、ABI 和 release.json 中的文件 SHA-256，再原子替换 App 目录，保留 config.yml、data/ 和日志，失败时恢复备份。更新 Core 或正在运行的 update 程序时使用独立的短生命周期替换进程。

默认临时目录是 update 插件目录下的 temp。helper 只处理更新计划记录的进程和路径，不按进程名杀进程，也不强制卸载单个 DLL。插件停止失败时，只有用户明确选择强制恢复，才允许终止本次会话的整个 Manager/Runtime；替换后必须验证启动，否则回滚。

update 还提供通用的 install、update 和 uninstall 动作。install 只接收来源标识并从 Release 的 release.json 发现插件，不要求手工输入下载地址；uninstall 删除插件程序目录，保留插件数据和配置。Core 不实现这些动作。
