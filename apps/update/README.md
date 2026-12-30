# 安装与更新

Windows x64 原生常驻 App。管理树双击「安装与更新」，打开「添加插件」，粘贴 GitHub 仓库链接（也接受 .git、SSH 仓库地址或本地目录）。点击「读取仓库」，普通源按 ZIP 文件名选择，签名源按插件 ID 选择。点击「下载安装」，看到「已排队」后正常退出 PlugHelm，重启查看结果。列表操作不加载插件，关闭窗口不停止检查。

### 普通 ZIP

普通 GitHub 正式版可放多个独立 ZIP。每个 ZIP 的根目录包含 plugin.yml、清单声明的 DLL 以及可选的同级文件。使用普通压缩工具即可，文件名使用英文字母、数字、点、下划线和连字符。无需签名工具、公钥、index.json 或指定流水线。目录、重名文件、重复插件 ID 和不支持的 ABI 会被拒绝。读取普通仓库只列附件，不下载所有包。选中后核对下载内容与 GitHub 附件的 SHA-256，缺少摘要时拒绝安装；本地目录则比较读取和下载时的摘要。实际 ID 和版本取自包内清单。Manager 在复制后和切换到最终目录后分别复核文件摘要。

首次安装全新 ID 时无需预填目标、路径或摘要。Manager 自动分配独立目录，新包默认禁用。回滚和卸载需要再次点击确认。常规插件在正常退出后切换。

## 批量操作

“检查全部”只比较版本，不提交安装。普通 ZIP 需下载附件读取内含的 plugin.yml；签名源只读取索引。勾选左侧复选框后点“更新选中”，或直接点“全部更新”。批量安装只处理已安装应用的更新稳定版，同一轮同一签名源只读一次索引，签名逐个验证。每项分别报告结果，失败不影响其他应用。点击行可查看详细原因。“已排队”要求正常退出并重新启动；“需授权”表示当前授权未允许目标或候选摘要。普通插件不能自行批准新版本。

「主程序和更新器」按平台发行版本一起升级。单项安装、勾选更新和全部更新共用同一入口；检查不会触发安装。仅使用发行版内置来源和公钥，签名覆盖平台版本、基础包及一次性程序摘要。排队成功后请从托盘正常退出，离线工具等 Manager 成功退出并取得目录锁，保留原有授权和业务数据，只切换两个主程序及更新器并重新启动。异常退出不提交。暂存目录在本 App 的 data/upgrade-*，结果见 result.txt；原文件保存在平台目录 .upgrade-*，paths.json 按索引对应备份。

## 更新源与调度（以下签名格式仅适用于已有签名源与官方组合）

已授权的应用通过 plugin.yml 的 metadata.distribution.source 和 metadata.distribution.ed25519 提供默认仓库与验证公钥。内置来源由平台列表提供；自定义值优先，取消自定义并保存即恢复默认。保存周期不复制默认值。config.yml 位于本 App 的 app/ 同级。已有签名源继续使用固定公钥，验签失败不降级。普通插件的 sources 条目不需要 public_key。

~~~yaml
sources:
  sample.tool:
    source: github:owner/repository
    public_key: "<64 个十六进制字符>"
    interval_hours: 24
    automatic: true
~~~

- source 也可为本地绝对目录。每个源对应一项应用和平台。周期 0 关闭定时任务，1–720 小时开启。启动后首次自动检查，保存后按新间隔计算。没有源不联网。自动更新只处理已安装应用的较新稳定版本；不重试已排队过的同一版本，手动操作仍可重试。检查权限和安装权限分开。
- 签名源使用 GitHub HTTPS 最新正式发布附件。同仓库共用一份 index.json，键是应用 ID，值包含 manifest（原始 JSON 字符串）和 signature（十六进制签名）。检查只读索引，安装才下载 {id}.zip。本地源目录采用相同结构。ZIP 内的 app/ 包含 plugin.yml、入口 DLL 及必要辅助文件；根目录的 release.json 和 release.sig 必须与索引吻合。release.sig 是对 release.json 原始字节的 Ed25519 签名（原始 64 字节），公钥为 32 字节小写十六进制。索引示例：

~~~json
{"id":"sample.tool","version":"1.2.0","platform":"windows","files":{"plugin.yml":"<sha256>","tool.dll":"<sha256>"}}
~~~

- 最多 64 个文件、合计 128 MiB，文件名限 ASCII 字母数字、点、下划线和横线。SHA-256 用小写十六进制。清单 ID、语义版本、ABI、平台、入口逐项复核。私钥不进入客户端。下载校验使用 reqwest、系统 TLS、ring 和 sha2，均只由本 App 引入。离线验证样例见 [test/check.py](test/check.py)。

## 组装新目录

基础包的 compose.exe 和更新器复用 ZIP 下载及验证代码，签名根来自选定的可信组合。组装固定来源、标签和应用版本，日常更新检查最新发行版。每一项包含 id、version、source 和相对 plugins 的 path，斜线表示嵌套分组。完全相同的项只下载一次，冲突或目标目录已存在时拒绝。仅显式 grant 进入 config.example.yml；未声明的应用禁用。新组合第一次启动会提示确认。不会编辑运行中的平台。可用 test/compose.py <基础包ZIP> <已发布的组合YAML> 验证，测试需要网络。

## v1 静态授权限制

按[开发规范](../../docs/development.md#插件开发与更新)，插件开发和更新不得要求手工预授权。本 App 没有平台配置写入权。以下仅展示当前 [v1 离线修订](../../docs/protocol.md#可选离线包修订实例上下文-v1)的隔离测试配置，不是接入步骤，也不能作为 A27 的通过证据。

~~~yaml
enabled:
  plughelm.update:
    manifest: "<清单摘要>"
    module: "<模块摘要>"
    access: [list, call, revise]
    bindings: {ui.dpi.v1: sample.preferences}
    targets: {sample.tool: "Tools/tool"}
  sample.tool:
    manifest: "<当前清单摘要>"
    module: "<当前入口摘要>"
    revisions: ["<允许的新版清单摘要>/<允许的新版入口摘要>"]
~~~

调用方须另外获准调用本 App 的 settings 或 check。新 ID 无需 targets，未启用包可由原安装方继续更新、回滚或卸载。已启用插件仍受静态目标和版本限制。签名有效也不会绕过版本授权。新安装且没有 enabled 条目的目标维持禁用。已启用目标变更需保留希望回滚的旧摘要对。Manager 在正常退出后重新核对权限及包文件，只切换 app/。启动失败的候选在下一次启动前还原。断连、清理失败不提交。恢复记录、业务配置和个人数据不随卸载删除。

## 验证

~~~powershell
cargo build --manifest-path apps/update/Cargo.toml --release --locked
python -B apps/update/test/check.py <包含独立构建的Manager、Runtime和更新DLL的目录>
python -B core/test/revisions.py <Core产物目录>
# 可选联网验收，在隔离目录安装选中的一个包
python -B apps/update/test/repository.py <产物目录> <GitHub仓库链接> <ZIP文件名或签名源ID> <预期插件ID>
~~~

Windows 需要 Rust、Windows 资源编译器。测试还使用 Python、PyYAML、cryptography 和 C 编译器。离线用例仅用短期测试密钥和临时目标，不要求 GitHub 发布或个人配置。联网验收使用已有的公开正式版。
