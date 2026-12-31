# 从 plugin.yml 到 index.yml

发行端从仓库根 plugin.yml 开始，只解析本仓库的清单。Core 不解释发行树。单插件仓库可以直接使用普通插件清单，默认目录为 ID。一个有名称的根组写 name、path、children；多个顶层组或独立插件并列时，根只写 children，不增加目录层级。例如：

```yaml
children:
  - name: 桌面工具
    path: desktop
    children:
      - path: capture
        manifest: capture/plugin.yml
  - name: 网络工具
    path: network
    children:
      - path: sshfs
        manifest: sshfs/plugin.yml
```

- path 是相对父节点的单个安装目录名，manifest 是相对仓库根的 plugin.yml 路径，指向一个插件或子组。可以内联组，也可以引用子组清单。叶子版本、ID、名称、metadata.distribution.source 和可选 distribution.asset 只在叶子清单里写一次。分组没有独立版本和可执行入口。
- 每层可同时有组和插件。拒绝超过 16 层的组、越界引用、重复引用或循环、重复插件 ID、同级路径冲突。构建计划只描述构建工具、附加文件和 Core，不维护第二份成员列表。
- 每次发布完整 index.yml，包含 platform、arch、children 树、bundle 和可选 core。组保留 name、path 和 children；叶子给出 id、name、version、path、source、asset 和 sha256。每个 ZIP 关闭后计算整个文件的 SHA-256，写在索引里。分组没有 ZIP。组合包是完整手动安装选项，不是每次都要下载的依赖。

## 安装端约定

这是独立安装器的消费规则，当前 Core 不提供在线安装界面。

1. 每个仓库只查一次最新正式 Release，从同一次发布取 index.yml 和所选资产。按 ID 比较插件自身版本，不能使用仓库标签替代；未列出的插件不自动卸载。
2. 选叶子只取该 ZIP，选组递归选择叶子。新装默认从 plugins/ 逐层拼接 path；单独选 capture 仍为 desktop/capture。用户可指定其他安装位置。拒绝越界、冲突或重复安装同一 ID。
3. 核对整个 ZIP 的 SHA-256 后再解压，核对清单、平台、架构、ABI 和入口；程序只放入目标 app/。为缺少标记的父组生成只含 name 的 group.yml，不覆盖用户已有组名。运行时按真实目录发现，部分安装不产生空的同级组。
4. 已安装项按 LIST 的 groups 目录分量和 folder 原位更新。停止成功后替换 app/，启动失败还原。卸载同样先停止，只删除 app/；保留同级配置、日志、截图和其他用户数据。未成功释放的模块不得覆盖或删除。
