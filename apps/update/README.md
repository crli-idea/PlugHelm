# PlugHelm Update

update 是独立 App，Core 不访问网络、不下载、不安装，也不认识任何仓库地址。它当前提供通用更新后端：默认临时目录是本插件目录下的 temp/，更新计划写入 update-plan.json，阶段写入 update-state。

更新计划由 update App 生成，update-helper.exe 只负责等待指定的 Manager/Runtime、备份目录、替换 staged 目录、写入阶段记录和失败回滚。helper 不按进程名杀进程，也不强制卸载单个 DLL。只有计划明确设置 force: true 时，才允许终止本次会话记录的进程。

计划包含 manager_pid、runtime_pid、force、timeout_seconds 和 targets。每个 target 有 destination、staged、backup 三个路径。helper 要求 staged 和 backup 位于 update/temp 下，目标位于安装根目录下。

默认目录布局：

    plugins/system/update/
    ├─ app/
    ├─ data/
    ├─ logs/
    └─ temp/

当前版本先完成停止、超时、明确的强制退出、备份、替换和回滚后端；GitHub Release 查询和原生列表界面接在这个状态机上，不进入 Core。

来源使用插件清单中的 metadata.distribution.source。界面中的安装操作接收来源标识并从 GitHub Releases 读取 release.json，用户不必手工输入 ZIP 地址。更新比较清单版本和 release.json 版本；卸载只删除插件 app/ 和空的插件目录，保留插件自己的 data/、config.yml 和日志。
