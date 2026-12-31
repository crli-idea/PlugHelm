# PlugHelm · Windows x64

完整包包含 Core、应用管理和托盘入口。解压到独立目录，双击 plughelm.exe。默认左键单击通知区域的 P 打开管理窗口，右键打开功能菜单。本版不包含 Update 插件，不提供在线安装和更新窗口。

发行索引改为 index.yml，递归列出插件名称、版本、默认相对目录及下载文件。每个 SHA-256 对应完整 ZIP，使用下载文件直接核对。独立插件包只包含 app/。管理窗口与托盘入口的插件版本未变。

截图、壁纸、托盘分组和 SSHFS 来自独立的 [TrayGroups](https://github.com/crli-idea/TrayGroups/releases)。按需将其组合包中的 plugins/ 目录合并到 PlugHelm 的同名目录，再启动程序。
