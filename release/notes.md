Windows x64 · 原生开发版

- 直接使用：下载 PlugHelm-v 开头的基础包，解压后双击 Start.cmd，检查首次授权并确认。含托盘入口、管理界面、安装与更新。
- 组装：将可信的 PlugHelm-Desktop.yml 拖到基础包中的 compose.exe 上。自动下载并验证三个官方应用和四个桌面插件，在 YAML 旁生成独立目录。使用其中的 Start.cmd。PlugHelm-Base.yml 仅选择官方应用。
- Core 独立包仅含两个运行程序。插件 ZIP 可以单独下载；index.json 供更新器使用。
- 请勿覆盖已有配置。已启用应用切换版本仍需预先授权对应摘要。Core 不自动更新。
