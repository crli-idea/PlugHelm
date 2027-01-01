# 安装与更新

已安装页只读取本地应用树。检查更新按 GitHub 仓库读取最新正式 Release。添加插件页接受 owner/repo 或 HTTPS 仓库链接。单选可修改末级目录名；多选使用发布者的默认相对目录。组包选择优先于同时勾选的子包。全量更新按版本是否不同或程序是否缺失选择，不阻止降级。卸载只移除程序和本地选择，不删除配置、截图等个人数据。

默认临时目录是本实例数据目录下的 temp/，在 config.yml 用 temp 设置。暂存和目标需位于同一卷。在线仓库须提供 [发行总清单](../../docs/collections.md)。助手仅在常驻会话中替换自身或 Core；等待两个进程句柄，超时不替换。错误记录在本次临时目录的 failure.log。

Windows 隔离验证：构建 Core、control、update 的 release 到同一 CARGO_TARGET_DIR，令 PH_TEST_BIN 指向该目录的 release 子目录，然后执行：

~~~powershell
cargo test --release --locked --manifest-path apps/update/logic/Cargo.toml
python -B apps/update/test/window.py $env:PH_TEST_BIN
python -B apps/update/test/restart.py $env:PH_TEST_BIN
~~~
