# 插件组与管理入口

> 历史资料：仅记录 Base v2，示例依赖的旧实现已移除。请勿用于当前构建或验收。见[现行规范](../../README.md)。

组只由使用者解释，管理器始终按插件 ID 工作。扩展仓库维护 collections/<id>/collection.yml，运行时以数据根下同名文件为准。每项有 id、name，可含 plugins（插件 ID 数组）、groups（内嵌组数组）。组路径用 / 分隔。根和同级组名标识唯一，插件全树唯一，最多 16 层，不能移动到自身后代。用户编辑整棵树存入管理插件的 settings，采用修订检查；不改发行清单。删除组保留成员，未分配插件单独列出。组操作先展开预览，逐项检查并报告，禁用项不能被启动或重启操作隐式启用。

可选 ui.yml 仅声明菜单、控件、命令和字段。缺省按组及成员名生成子菜单；不执行脚本。仅向声明了命令的提供者提交用户选择。业务插件、CLI、更新和管理界面共用分组与授权规则，不能向管理器加入业务分支。

## 实施与验收

管理器增加显式选择的本机入口；Tokio net 复用现有单线程运行时，Windows 通过 windows-sys 校验本机进程与用户，Linux 使用 Unix socket 对端凭据。管理器没有插件或工具库依赖。插件侧采用可选的纯 Rust 声明模型和 Win32 控件（Windows 专用 feature），共用菜单与表单；无图形环境只编译数据模型和命令行。更新器独立使用散列、签名校验和 HTTPS，避免把网络和包操作带进宿主。测试在临时目录覆盖未授权、撤权、错目标、并发冲突、分组、命令、更新失败回滚和 UI 实际操作。不得用本机正式配置测试。

## 本机管理通道

`serve` 默认不监听。`serve --local` 额外接受本机客户端；`daemon` 只监听本机通道，管理员可用获授权的 exit 请求正常结束。管理器仍由自身持有 root 锁。每连接一条 JSON 行，沿用现有 id、op、plugin、revision、params、patch 和 result/error；无网络端口。仅直接用户通道（stdin 或离线 request）可发 access：

```json
{"id":1,"op":"access","plugin":"example","revision":1,"patch":{"list":["*"],"config":["example"],"commit":["example/theme"],"call":["other/open"]}}
```

授权持久化到目标节点 access，绑定已安装的可执行入口。patch 替换全部本地权限，空对象撤销。按操作列举目标，* 表示该操作的全部目标，call 必须指定插件和命令。每次按 OS 用户、实际客户端入口、启用状态和当前授权重新检查。不得以本机入口转授 access/grant/revoke。本机用户负责保护运行目录和授权软件，进程隔离不是同用户下的权限沙箱。升级时仅安装可信、经验证的包。

地址用规范化数据根的 FNV-1a 64 小写十六进制（16 位），Windows 路径先转小写 UTF-8，命名管道前缀 `\\.\pipe\plughelm-`；Linux 按原路径字节，抽象 Unix 地址为 NUL + plughelm-UID-哈希。每次最多 32 个会话，请求限 64 KiB，读取超时 3 秒；传输失败不重放。用户授权本机 call 可以显式触发按需服务；插件管道反向调用仍只限 v2 授权的就绪实例。

隔离验证：python manager/test/local.py target/release/plughelm.exe；Linux 改用相应管理器路径。

## 界面

插件包的 ui.yml 支持 menu.default（一个已声明命令）、menu.visible 和 menu.items；每项可为 command + label、action: settings + label 或 separator: true。组级 ui.yml 可列出 group、plugin、separator 和 action: group.settings；未列出的成员追加在后面。没有声明时自动使用名称与树结构。settings.fields 指定 key、type、label 及可选 min/max、unit、choices，支持 text、number、bool、select、file、directory、json。展示层的校验不替代业务验证。Windows 后端为 Win32，Linux 只提供无界面数据模型和 CLI。

管理器不读取以上文件。管理端用配置事务保存用户的树结构，每个组操作先展示目标集合；自动更新默认关闭。已确认的发行组合可带初始化脚本，未确认时所有插件保持禁用。任何目录移动不得改变个人数据位置。
