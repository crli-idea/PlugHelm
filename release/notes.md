# 发行说明

发行组合由 release/plan.json 定义。打包脚本负责构建指定组件、写入插件清单和资源，并在每个 App 包的 release.json 中记录文件 SHA-256。运行时不读取运行目录中的额外校验文件，也不保存访问控制状态。

未来更新程序应作为独立 App，从清单 metadata.distribution.source 查找候选版本，验证后再替换目标 App；Core 不承担安装和回滚。
