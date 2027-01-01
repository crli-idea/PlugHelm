# 应用树

唯一的本地清单为 data/plugin.yml，记录实际选择的完整内联树。根 children 包含各来源的根节点。插件在 plugins/<相对路径>/，配置、日志、资源在 data/<相对路径>/。用户选择的安装目录覆盖节点默认 path，更新沿用实际路径。局部 id 同级唯一（小写字母、数字、下划线、连字符），完整 ID 用点连接。path 默认是 id，逐级拼接，不允许绝对路径、越界、同级重名、链接跳转。最多 16 层。

发行端每个仓库从 plugin.yml 开始，可直接内联子树，也可以通过 manifest 引用清单。源码引用相对仓库根；远端引用是同一次发布中以 plugin.yml 结尾的文件名，可用 source 切换仓库。禁止循环。独立来源默认取最新正式 Release 的 plugin.yml。发布根可直接是一个节点，也可以是只含 children 的虚拟根。

~~~yaml
id: tools
name: 工具
source: owner/tools
version: "2.0.0"
asset: tools.zip
sha256: "完整组合包的 64 位十六进制摘要"
children:
    -   id: clock
        name: 时钟
        version: "1.1.0"
        entry: clock.dll
        platform: windows
        arch: x86_64
        abi: 1
        mode: resident
        actions: {}
        asset: clock.zip
        sha256: "完整单包的 64 位十六进制摘要"
~~~

entry 表示运行入口。含 entry 的节点必须显式声明 platform、arch 和 abi；纯组节点不声明运行目标。当前主机只接受 platform 为当前系统、arch 为当前 CPU、abi 为 1 的节点。asset 表示可直接选择的安装单元，与 entry 独立。组包包含自身及所有后代的程序，根目录相对该节点；子包只包含自身子树。无独立包的节点随最近有包的祖先操作。选择组合包时不再处理它覆盖的子包。完整便携包另含 Manager、Runtime 和初始 data/plugin.yml，仅供全新目录解压。Core 的 asset 单列，不能覆盖用户目录。

查找只获取清单，按仓库去重。所有文件都从 `https://github.com/<owner>/<repo>/releases/latest/download/<文件名>` 下载：根清单固定为 `plugin.yml`，子清单和 ZIP 文件名严格取自当前清单。解析失败整次操作不提交。按完整 ID 比较版本，允许低版本替换。整组更新以远端子树为准，移除不再提供的程序；单个更新保留兄弟。卸载删除选中程序及本地树记录，保留 data。缺失程序可按本地选择修复。安装器在独立暂存目录校验并准备，停止目标后交换程序目录，交 Manager 提交，启动失败恢复。更新自身或 Core 必须在会话退出后执行。
