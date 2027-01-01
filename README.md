# PlugHelm v1.0

PlugHelm 是跨平台插件运行平台。它提供统一的插件清单、运行目录、动态库 ABI、进程 IPC、生命周期、状态和平台诊断。

插件开发者必须遵守 [插件开发规范](docs/plugin-development.md)。插件负责业务、配置、数据、日志、UI、平台实现、测试和发布，Core 只负责公开契约和运行机制。

平台的意义是让独立发布的未知插件在不修改 Core 的情况下运行。TrayGroups 和 NetDesk 是使用平台的独立项目，业务代码、业务 UI、配置、数据、资源和业务测试不属于 PlugHelm Core。

## 插件包

每个插件包只包含以下内容。

```text
plugin.yml
插件程序
必要的只读资源
```

插件清单固定为 `plugin.yml`。不使用 `plugin.json`，不使用第二份插件索引，不使用签名系统。

## 插件类型

`kind: library` 表示动态库插件。Linux 使用 `.so`，Windows 使用 `.dll`，通过公开 C ABI 调用。

`kind: process` 表示进程插件。Core 启动入口程序，通过公开 IPC 协议调用。

两种类型都必须显式声明 `platform`、`arch` 和对应的 `abi` 或 `protocol`。

## Core 边界

Core 负责发现、校验、匹配、启动、调用、停止、清理和诊断。Core 不负责业务 UI、网络业务、插件配置、插件数据、插件资源、插件安装或插件更新。

## 运行目录

```text
root/
    plughelm
    plugins/<path>/plugin.yml
    plugins/<path>/<程序和只读资源>
    data/<path>/
```

运行根目录必须通过参数明确指定。Core 不根据自己的可执行文件位置猜测运行根目录。
