# Docker 部署

PlugHelm Core 可以在 NAS 的 Linux Docker 中运行。Windows 托盘、Win32 管理窗口和 Windows 专用 App 不放进这个镜像；它们使用 Windows 构建流程单独发布。

构建镜像：

```bash
docker build -f docker/core-linux.Dockerfile -t plughelm-core:local .
```

准备应用树后运行：

```bash
docker run -d --name plughelm-core \
  -v /srv/plughelm:/var/lib/plughelm \
  plughelm-core:local --run
```

`/srv/plughelm/data/plugin.yml` 是唯一清单，程序放在 `/srv/plughelm/plugins/`，配置和数据放在 `/srv/plughelm/data/`。每个可运行节点必须声明匹配 Linux 和 CPU 架构的 `platform`、`arch` 与 `abi: 1`；Windows 节点不会在 Linux 容器中启动。

跨平台 App 需要分别发布对应目标的 ZIP。Core 只负责发现、加载、生命周期和路由，不提供托盘、桌面截图或 Windows 界面。
