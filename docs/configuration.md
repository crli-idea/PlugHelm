# 配置

运行目录中的 group.yml 只保存分组显示名称。每个 App 在自己的插件目录旁保存 config.yml、data/ 和日志；只有该 App 负责解释和写入这些文件。Manager 不合并 App 的业务配置。

plugin.yml 是发现清单，不是用户配置。metadata.distribution.source 可用 github:owner/repository 形式描述更新来源；Core 只透传该字段，不访问网络。
