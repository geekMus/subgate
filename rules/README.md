# 项目规则目录（Project Rule Catalog）

本目录是 Subgate 项目规则（预设规则）的**唯一真相源**。网关既把它作为远程规则源（跟随 `main` / `dev` 分支），也在编译期通过 `include_str!` 内嵌同一份文件作为离线兜底。

## 结构

```
rules/
  catalog.json                 结构化清单（唯一入口）
  presets/*.ini                规则本体（subconverter 的 [custom] 段静态基座）
```

## 通道（channel）

| 分支 | 通道 | 说明 |
| --- | --- | --- |
| `main` | `stable`（正式版） | 对外默认使用 |
| `dev` | `test`（测试版） | 仅显式应用时生效，公开页永不自动拉取 |

两个分支的目录结构必须保持一致；网关按「内容指纹」判断两通道是否等价：指纹相同则只暴露正式版。

## 发布流程

1. 在 `dev` 修改 `presets/*.ini`。
2. 同步更新 `catalog.json`：`version`、`items[].sha256`、必要时 `updatedAt`。
3. 运行 `cargo test project_rules` 校验 `sha256` 与文件一致（CI 会拦）。
4. 合入 `main` 后，正式版即自动生效，无需发版。
