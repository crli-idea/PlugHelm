# 插件发行规范

每个插件仓库都必须在仓库根目录发布 `plugin.yml`。它是插件、插件组和发行包的唯一描述文件。更新器只从仓库最新正式 Release 的附件读取这个文件和清单中声明的 ZIP，不读取源码分支，不遍历历史 Release，也不猜测附件名称。

## 文件和格式

- 文件名固定为 `plugin.yml`。
- 编码固定为 UTF-8，文件末尾保留一个换行。
- 每层使用 4 个空格缩进，禁止 Tab。
- 列表项相对父键再缩进 4 个空格。
- `id` 使用小写字母、数字、连字符和下划线，长度为 1 到 96 个字符。
- 同一父节点下的 `id` 必须唯一，`path` 也必须唯一且只能是单层安全目录名。
- 完整 ID 由祖先 ID 和当前 ID 用 `.` 连接。
- `source` 只写 GitHub 仓库，例如 `crli-idea/TrayGroups` 或 `github:crli-idea/TrayGroups`。不能写 Release URL、ZIP URL 或带令牌的地址。

发行根可以直接描述一个节点，也可以只包含 `children` 的虚拟根。子节点可以内联，也可以使用 `manifest` 引用另一个以 `plugin.yml` 结尾的清单。引用不得循环，最多 16 层。

## 节点字段

节点至少要有 `id`、`name` 和 `version`。`path` 省略时等于 `id`。

插件组节点可以有 `children` 和 `asset`。只有包含 `entry` 的节点才是可运行节点。纯插件组不能声明 `platform`、`arch` 或 `abi`。

可运行节点必须包含：

```yaml
id: tray
name: 托盘管理
version: "4.2.0"
source: crli-idea/TrayGroups
path: tray
entry: traygroups.dll
platform: windows
arch: x86_64
abi: 1
mode: resident
actions: {}
```

字段含义如下：

| 字段 | 要求 | 含义 |
| --- | --- | --- |
| `id` | 必填 | 当前节点身份，不是权限名 |
| `name` | 必填 | 面向用户的显示名称 |
| `version` | 必填 | 当前节点版本，作为更新比较依据 |
| `source` | 建议必填 | 提供当前节点清单和 ZIP 的 GitHub 仓库 |
| `path` | 可选 | 安装目录名，省略时使用 `id` |
| `entry` | 运行节点必填 | ZIP 解压后的入口文件名 |
| `platform` | 运行节点必填 | `windows`、`linux` 或其他 Rust 目标平台名称 |
| `arch` | 运行节点必填 | 例如 `x86_64`、`aarch64` |
| `abi` | 运行节点必填 | 当前公开 ABI 版本，当前值为 `1` |
| `mode` | 运行节点必填 | 当前运行模式为 `resident` |
| `actions` | 运行节点必填 | 公开动作名到入口动作的映射 |
| `children` | 组节点可选 | 子插件或子插件组 |
| `asset` | 可选 | 当前节点可直接安装、更新或卸载的 ZIP 文件名 |
| `sha256` | 有 `asset` 时必填 | 整个 ZIP 文件的 64 位十六进制 SHA-256 |
| `manifest` | 引用节点使用 | 同一次 Release 中另一个 `plugin.yml` 文件名 |

## 多平台发行包

每个运行节点必须为每个支持的平台和架构发布独立 ZIP。清单中的 `platform`、`arch` 和 `abi` 必须与 ZIP 内的实际程序一致。Core 使用 `packages` 为不同目标选择发行包，普通插件可以使用多个带不同平台字段的节点，或者为每个平台发布独立清单。

Core 的形式如下：

```yaml
core:
    id: plughelm.core
    source: crli-idea/PlugHelm
    version: "0.7.6"
    packages:
        windows-x86_64:
            asset: PlugHelm-Core-windows-x64.zip
            platform: windows
            arch: x86_64
            abi: 1
            files:
                - plughelm.exe
                - plughelm-runtime.exe
            sha256: "整包 SHA-256"
        linux-x86_64:
            asset: PlugHelm-Core-linux-x86_64.zip
            platform: linux
            arch: x86_64
            abi: 1
            files:
                - plughelm
                - plughelm-runtime
            sha256: "整包 SHA-256"
```

运行时只接受当前平台、当前 CPU 架构和 ABI 版本完全匹配的节点。不会从文件名、父组或当前目录推断架构。

## ZIP 规则

- ZIP 文件名必须由当前 `plugin.yml` 的 `asset` 字段给出。
- ZIP 必须附在同一个仓库的最新正式 Release 中。
- `sha256` 必须对关闭后的完整 ZIP 计算，不能对解压后的文件逐个计算。
- 更新器先下载并校验完整 ZIP，再解压到独立暂存目录。
- ZIP 内只能包含当前节点声明的程序和资源，不能通过符号链接、绝对路径或 `..` 越出目标目录。
- 组合 ZIP 的根目录对应当前节点。组合 ZIP 可以包含所有后代程序，独立子 ZIP 也可以单独发布。
- `asset` 与 `entry` 相互独立。组节点可以有组合 ZIP，叶子运行节点也可以有自己的 ZIP。
- 发行包中不得包含 `release.sig`、公钥、私钥、授权表或第二份索引文件。

## 发布和更新流程

发布者按以下顺序操作：

1. 更新 `plugin.yml` 中受影响节点的 `version`、`source`、`children`、`asset` 和 `sha256`。
2. 为每个支持目标构建对应 ZIP。
3. 关闭 ZIP 后计算 SHA-256，并把结果写回清单。
4. 在 GitHub Release 中上传 `plugin.yml` 和清单引用的所有 ZIP。
5. 用发行检查脚本验证清单、路径、平台字段、ZIP 名称和整包 SHA-256。

更新器只请求：

```text
https://github.com/<owner>/<repo>/releases/latest/download/plugin.yml
https://github.com/<owner>/<repo>/releases/latest/download/<asset>
```

检查更新时按完整 ID 比较版本。用户选择组更新时，远端子树决定该组成员，新增成员会安装，远端删除的成员会卸载，下载或解析失败不能被当成删除。用户只更新单个子节点时，兄弟节点保留。更新失败时保留原程序和原清单，用户数据位于 `data/`，不能被包覆盖。

## 发布前检查

插件作者在发布前必须确认：

- 根目录存在 `plugin.yml`，并且 YAML 可以解析。
- 所有节点的 `id`、`path`、`version` 和 `source` 有效。
- 含 `entry` 的节点都有 `platform`、`arch`、`abi`、`mode` 和 `actions`。
- 每个 `asset` 都是同一 Release 中存在的 ZIP。
- 每个 ZIP 的 SHA-256 与清单一致。
- ZIP 内没有越界路径、符号链接或未声明的程序入口。
- Windows 和 Linux 包分别在对应环境构建和测试，不能用 Windows 测试替代 Linux 测试。
- 修改后的清单和程序能在独立暂存目录安装、启动、停止和卸载。

仓库维护者必须在发布记录中写明支持的平台、架构、ABI、清单版本和附件名称。发布包不能依赖发布者本机的目录结构、个人配置或额外工具。
