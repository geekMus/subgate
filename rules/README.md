# 项目规则目录（Project Rule Catalog）

本目录是 Subgate 项目规则（预设规则）的**唯一真相源**。网关既把它作为远程规则源（跟随 `main` / `dev` 分支），也在编译期通过 `include_str!` 内嵌同一份文件作为离线兜底。

## 结构

```
rules/
  catalog.json                 结构化清单（唯一入口）
  presets/*.ini                规则本体（subconverter 的 [custom] 段静态基座）
  rulesets/*.list              内置默认规则集（编译期内嵌，首次迁移写入 rule_sets 表，如 subgate-direct.list）
  cm-acl-rule-configs.json     可选导入的第三方 CM / ACL 静态规则包（subgate.remote-configs 格式，由后台 `/api/admin/remote-config-presets` 以仓库 RAW 地址暴露给公开服务配置导入下拉，不参与 catalog.json 自动同步）
```

## 通道（channel）

| 分支 | 通道 | 说明 |
| --- | --- | --- |
| `main` | `stable`（正式版） | 对外默认使用 |
| `dev` | `test`（测试版） | 仅显式应用时生效，公开页永不自动拉取 |

两个分支的目录结构必须保持一致；网关按「内容指纹」判断两通道是否等价：指纹相同则只暴露正式版。

对外入口：规则管理页的「导入规则」弹窗（「项目预设」页签）与公开服务配置单项「规则地址」输入框的预设下拉直接消费 `catalog.json` 清单；公开服务配置「导入规则配置」弹窗的「规则配置地址」下拉消费 `cm-acl-rule-configs.json` 的仓库 RAW 地址（可通过 `REMOTE_CONFIG_PRESET_RAW_BASE` 覆盖）。
清单不维护人工版本号，`updatedAt` 仅用于展示「上次更新时间」，新鲜度由 sha256 与内容指纹判定。

## 发布流程

1. 在 `dev` 修改 `presets/*.ini`。
2. 同步更新 `catalog.json`：`items[].sha256`，并把 `updatedAt` 改成当前时间戳（毫秒）。
3. 运行 `cargo test project_rules` 校验 `sha256` 与文件一致（CI 会拦）。
4. 合入 `main` 后，正式版即自动生效，无需发版。
