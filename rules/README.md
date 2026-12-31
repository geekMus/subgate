# 项目规则预设

每个预设独占 `rules/presets/<id>/`。目录名就是导入 ID 和公开地址中的标识，展示名称可以单独修改。已发布的 ID 保持稳定。新 ID 使用小写英文、数字和单个连字符，分流规则最长 43 字符，规则集最长 59 字符，预留 `--dev` 后缀。

| 目录 | 元数据 | 正文 | 首次部署 |
| --- | --- | --- | --- |
| [cm-online-full-cf](presets/cm-online-full-cf/) | `manifest.json` | `routing.ini`，Subconverter 的 `[custom]` 段 | `primary` 指定的分流规则与公开页默认项 |
| [cn-game-cdn-direct](presets/cn-game-cdn-direct/) | `manifest.json` | `rules.list`，每行一条 | 由首装分流规则引用，随之写入规则集库 |

## 新增或更新

1. 复制同类型目录，用可辨认的 ID 命名。填写 `name` 和 `description`。分流规则可填 `kind` 和 `tags`，整个目录仅有一份分流规则标记 `primary: true`。规则集指定 `behavior`，可选 `classical`、`domain`、`ipcidr`。
2. 编写正文。分流规则通过 `ruleset=🎯 全球直连,ruleset:cn-game-cdn-direct` 引用规则集，按出现位置决定匹配顺序。运行时策略由网关在转换时应用。
3. 在项目根目录运行 `bun run rules:catalog`，把预设目录和生成的 [catalog.json](catalog.json) 一起提交。脚本按目录名称排序，从正文提取依赖，按 LF 计算 SHA-256，仅在清单变化时更新 `updatedAt`。清单继续使用 v1 格式。
4. 运行 `bun run check` 和 `bun run test`。前者包含只读的 `bun run check:rules`，后者核对离线正文、语法与依赖。发布到 `dev` 后可选用开发版，合入 `main` 后更新稳定版。

## 加载与兼容

- 网关先校验清单、正文与依赖，再整体替换对应通道的缓存。刷新失败时沿用已校验缓存。离线稳定版使用编译时打包的同一份目录。新增预设可直接通过远端清单分发。
- 稳定版使用 `<id>`，开发版使用 `<id>--dev`。接口保留 `stable` 与 `test`。开发版分流规则引用同通道的规则集。导入与重置在一个事务内补齐缺失的预设依赖，已有规则集保留本地编辑和分享设置。删除后重启仍保持删除状态。
- 升级时，`subgate-default` 与 `subgate-direct` 迁移到上表中的 ID，同步更新已有分组、规则引用和版本快照。旧实例地址继续按原通道解析。若新 ID 已被本地记录占用，则两条记录各自保留。
- [cm-acl-rule-configs.json](cm-acl-rule-configs.json) 是按需导入的第三方 CM / ACL 静态规则配置包，由 `/api/admin/remote-config-presets` 提供仓库地址，来源可通过 `REMOTE_CONFIG_PRESET_RAW_BASE` 指定。
