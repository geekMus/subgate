<p align="center">
  <img src="src/web/assets/brand-mark.svg" width="96" height="96" alt="Subgate logo">
</p>

<h1 align="center">Subgate</h1>

<p align="center"><strong>独立实现的订阅转换防护网关与运维控制台，兼容 subconverter 协议。</strong></p>

<div align="center">

[![Docker Image](https://img.shields.io/badge/ghcr.io-geekmus%2Fsubgate-2496ed?style=flat-square&logo=docker&logoColor=white)](https://github.com/geekMus/subgate/pkgs/container/subgate)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-edition%202024-ce422b?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?style=flat-square&logo=vue.js&logoColor=white)](https://vuejs.org)
[![TypeScript](https://img.shields.io/badge/TypeScript-6-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Bun](https://img.shields.io/badge/Bun-1.3-f472b6?style=flat-square&logo=bun&logoColor=white)](https://bun.sh)

**中文** | [English](README_EN.md)

</div>

---

Subgate 位于客户端与 `subconverter` 之间，单进程分别监听公网、管理和私有回读端口；后台配置存放在 SQLite，前端静态资源编译期嵌入，单容器即可部署。支持中英双语与亮/暗主题。

## 核心功能

- **节点脱敏默认开启**：新实例可直接接入公网 Subgate 或可信私有执行器，无需公网回调。后台保存的开关优先于 `NODE_MASK_ENABLED`。普通第三方转换器需要显式关闭脱敏，可能收到原始订阅地址。
- **OpenClash 代理提供者**：Mihomo 完整配置保留原有节点与策略组，并以[内联代理集合](docs/EXCHANGE.md#openclash-和-mihomo-的代理提供者)显示最终订阅；下载器无法识别时可用 `target=mihomo`。
- **订阅链接**：已配置的公开服务地址始终优先（包括回环地址）。仅在留空时，后台使用浏览器访问的主机名与用户端口 `PORT` 生成聚合链接和短链。反代使用不同域名或映射端口时，请显式填写对外地址。原生转换的 Clash 系输出可保留混合列表中的分流规则，对不支持的 `URL-REGEX` 单独计数，详见[规则兼容说明](docs/EXCHANGE.md#a-本地规则与输出子集)。
- **端口隔离**：公网口（默认 `27100`）提供 `/sub`、兼容转换路径、原生转换 `/api/exchange/v2/*`、短链 `/d/<code>`、聚合订阅 `/agg/<token>`、公开页、`/version` 与 `/healthz` 等；管理口（`27101`）提供后台、`/api/admin/*` 与 `/metrics`。镜像还声明私有回读口（`27104`），仅供可信后端使用。不要使用 `-P` 发布全部端口。参见[内网与公网能力报告](docs/EXCHANGE.md#内网与公网能力报告)。
- **防护与审计**：六类黑名单（IP / CIDR / 域名 / 订阅链接 / 订阅 ID / UA）、按 IP 与订阅 ID 限流、自动封禁、可信代理 IP 解析、统一 SSRF 出站防护；完整请求日志与订阅统计（不保存节点内容与响应正文）。
- **多后端与缓存**：支持按权重分配、低延迟优先、按来源固定，可设置试用后端、故障转移、自动暂停与恢复，并查看权重建议；内存缓存支持并发合并与全池故障旧缓存回退；传统转换支持另一台 Subgate 级联（深度上限 16），原生转换支持最多 4 跳 HTTPS 级联。后端池单独提示自身实例、级联循环、深度超限及远端未就绪，详见[交换诊断](docs/EXCHANGE.md#后端池诊断)。
- **受保护的转换**：私有回读与公网原生转换共用同一引擎。发起网关 A 拉取真实订阅、处理规则、执行动态后处理并渲染。需要执行器时，私有转换器或公网 Subgate 只处理匿名节点，A 核验匿名 ID 顺序回执。探测或执行失败不降级为明文转发。普通、不受保护的请求可独立使用传统第三方转换器，可能向其提供源 URL。
- **本地 A + 单一公网 B**：A 只需出站访问源、规则依赖和 B，无需本地转换器或公网回调。在后端池填写 B 的 HTTPS 主地址并检测原生转换能力，即可用于 `/sub`、公开页、短链和带规则聚合。B 可继续转交下一台 HTTPS Subgate C；中继需支持 `cascade-v2`，仅末端网关需要私有执行器。匿名任务也消耗下游配额，私用中继请配置凭证模式。详见[支持子集与迁移](docs/EXCHANGE.md)。
- **公开页能力预检**：生成、预览与快捷导入前检查目标、选项及可用路径，不代替实际拉取。原生转换支持 Clash 系、Sing-box、Surge、Loon、Surfboard、Quan/QuanX、Mellow 等子集；完整配置需要分流规则。纯节点格式和「仅输出节点信息」模式不附带规则；自动判断为 Shadowrocket 或 V2Ray 时也只输出节点。可选 `EXCHANGE_INSERT_FILE` 仅由管理员在启动时指定，最多 1 MiB，节点可供所有使用插入功能的人获取，勿放私人节点。
- **订阅聚合**：管理订阅源（批量导入、并发刷新、节点查看、流量/到期展示与卡片直显地址）与聚合分组（过滤、去重、排序、地区重命名、实时预览、隐藏流量/到期与禁止浏览器访问），输出私有 `/agg/<token>` 订阅（自动识别客户端格式、直用分组名、支持 `?raw=1` 与规则覆盖），并可为分组设置最大访问次数；订阅源日志与聚合分组订阅日志采用统一代码视图风格，聚合分组日志支持导出当前页 JSON。
- **用聚合链接再次转换**：把本站 `/agg/<token>` 或直达分组的本站短链填入公开页，直接读取已处理的节点，只套用本次选择的规则。使用本站内网地址无需开放内网访问。跨站聚合直链遵循常规出站策略，默认拒绝内网地址。[计次和隐私边界](docs/EXCHANGE.md#公开页预检与聚合)。
- **规则中心与检验**：可视化编辑/校验/预览/发布规则（可从项目预设、远程地址或本地文件导入分流规则与规则集。分流规则支持静态 INI 与 Subgate JSON 备份，列表和编辑器都可导出），支持静态删组与 Clash/Mihomo 动态策略（地区分组、隐藏策略组、清理纯直连组、防 DNS 泄露及 DNS 组引用同步）；后台与公开页的检验报告会按当前配置列出已启用的动态策略及其作用，工作台可直接检验未保存的改动；每次发布/恢复保留最近 20 份快照，支持差异对比与一键回滚为草稿。
- **公开页**：轻量单页转换器（短链优先、二维码、一键导入、自定义默认命名模板），支持生成前「先检查」订阅快检与结果预览、本地预设/最近记录（不存订阅源）、手动导入兜底指引；中英双语与亮/暗主题。
- **数据加密**：订阅地址（含订阅源抓取日志）与上游后端 Token 等敏感字段通过 `db.key`（AES-256-GCM）加密落库；已登录管理端直接展示完整明文，方便排查与管理。
- **托管转换器（仅 Docker）**支持一键安装、蓝绿更新、回滚、自动检查更新与自定义容器配置（网络/挂载/DNS/Hosts/环境变量）。容器默认在退出后重启，手动停止的实例会保持停止。可在容器配置中更改重启策略。
- **运维与安全**：Argon2 密码、可选 TOTP 两步验证（开启后禁用密码 Bearer）、Prometheus `/metrics`、配置导入导出、存储清理、系统一键自检与 GHCR 版本检测。
- **规则管理**支持分流规则和规则集。开启分享后，`/rules/<id>.ini` 提供已发布的静态分流规则，按匹配顺序引用本地和远程规则集的地址。编辑时可按名称或 ID 选择本地规则集，规则行、检验报告、INI 预览与默认导出使用同一份公开引用地址。独立导出也可选择展开本地规则集。静态结构无效时，预览会提示具体原因并暂停复制。`/rulesets/<id>.list` 提供完整规则集正文，规则集保存后客户端下次拉取即可读到新内容。动态策略由网关在转换时应用。每份预设独立存放在 `rules/presets/<id>/`，运行 `bun run rules:catalog` 自动生成依赖、摘要与清单。网关从稳定版（`main`）或开发版（`dev`）拉取并校验，离线时可用内嵌稳定版。详见[预设维护指南](rules/README.md)。
- **地区分组与节点命名**可在「规则管理 → 编辑 → 动态」设置。默认按服务器 IP 的高可信归属地分组并保留原名，香港、台湾、澳门独立成组。中转节点的入口和出口可能位于不同地区，可选「标注入口」同时显示入口地区与原名，也可选「地区编号」统一命名。无法确定地区时按兜底设置处理。
- **容器自更新**：在后台「版本信息」弹窗中支持官方镜像（`ghcr.io/geekmus/subgate`）一键更新：满足单副本容器、已挂载独立 `/data` 与 Docker socket（或可用代理）时，自动执行 SQLite 在线备份、拉取并校验镜像摘要、重建容器与双端口健康检查，失败自动回滚并保留备份；未挂载 Docker socket 不影响核心订阅转换，弹窗直接给出挂载指引与手动更新命令。首次从旧版升级请先手动更新至包含本功能的版本。更新过程按阶段展示（准备 / 备份数据库 / 拉取镜像 / 切换容器 / 启动 / 健康检查），进行中的更新刷新页面后自动接管，已结束的进度与历史不再回放。

## 界面预览

### 桌面端

| | |
| --- | --- |
| <img src="docs/screenshots/zh/desktop/portal-light.png" width="520" alt="公开页 · 亮色"><br>公开页 · 亮色 | <img src="docs/screenshots/zh/desktop/portal-dark.png" width="520" alt="公开页 · 暗色"><br>公开页 · 暗色 |
| <img src="docs/screenshots/zh/desktop/overview.png" width="520" alt="运行概览"><br>运行概览 | <img src="docs/screenshots/zh/desktop/logs.png" width="520" alt="请求日志"><br>请求日志 |
| <img src="docs/screenshots/zh/desktop/subscriptions.png" width="520" alt="订阅统计"><br>订阅统计 | <img src="docs/screenshots/zh/desktop/aggregates.png" width="520" alt="聚合分组"><br>聚合分组 |
| <img src="docs/screenshots/zh/desktop/backends.png" width="520" alt="后端池"><br>后端池 | <img src="docs/screenshots/zh/desktop/converters.png" width="520" alt="托管转换器"><br>托管转换器 |
| <img src="docs/screenshots/zh/desktop/rules.png" width="520" alt="规则管理"><br>规则管理 | <img src="docs/screenshots/zh/desktop/nodemask.png" width="520" alt="节点脱敏"><br>节点脱敏 |
| <img src="docs/screenshots/zh/desktop/settings.png" width="520" alt="防护与日志"><br>防护与日志 | <img src="docs/screenshots/zh/desktop/blacklist.png" width="520" alt="黑名单"><br>黑名单 |
| <img src="docs/screenshots/zh/desktop/public-page-light.png" width="520" alt="公开服务配置 · 亮色"><br>公开服务配置 · 亮色 | <img src="docs/screenshots/zh/desktop/public-page-dark.png" width="520" alt="公开服务配置 · 暗色"><br>公开服务配置 · 暗色 |
| <img src="docs/screenshots/zh/desktop/system.png" width="520" alt="安全与维护"><br>安全与维护 | <img src="docs/screenshots/zh/desktop/login.png" width="520" alt="登录"><br>登录 |

### 移动端

| <img src="docs/screenshots/zh/mobile/portal-light.png" width="150" alt="公开页 · 亮色"><br>公开页 · 亮色 | <img src="docs/screenshots/zh/mobile/portal-dark.png" width="150" alt="公开页 · 暗色"><br>公开页 · 暗色 | <img src="docs/screenshots/zh/mobile/overview.png" width="150" alt="运行概览"><br>运行概览 | <img src="docs/screenshots/zh/mobile/logs.png" width="150" alt="请求日志"><br>请求日志 |
| --- | --- | --- | --- |
| <img src="docs/screenshots/zh/mobile/aggregates.png" width="150" alt="聚合分组"><br>聚合分组 | <img src="docs/screenshots/zh/mobile/rules.png" width="150" alt="规则管理"><br>规则管理 | <img src="docs/screenshots/zh/mobile/backends.png" width="150" alt="后端池"><br>后端池 | <img src="docs/screenshots/zh/mobile/login.png" width="150" alt="登录"><br>登录 |


## 快速开始

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时使用；首次登录后请立即在「系统 → 安全与维护」修改）。

### Docker Compose（推荐）

```bash
docker compose up -d
```

- 公开页：`http://<host>:27100/`
- 转换入口：`http://<host>:27100/sub?target=clash&url=...`
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅回环，远程建议 SSH 端口转发）

首次初始化时，订阅转换总开关开启的站点默认公开原生转换服务，关闭的站点默认禁用。仅供指定网关使用时，请先在反代限制 `/api/exchange/v2/`，然后在「系统 → 公开服务配置 → 原生转换服务」按[凭证迁移指南](docs/EXCHANGE.md)配置。

首次启动后端池为空，请登录后台在「托管转换器」安装或「后端池」手动添加。默认挂载 `docker.sock`（等同宿主机 root 权限），不需要时请移除或叠加 `docker-compose.managed.yml` 使用受限代理。详见 [docs/DEPLOY.md](docs/DEPLOY.md)。

### 源码开发

需 Bun ≥ 1.3.14 与 Rust stable（edition 2024）：

```bash
bun install --frozen-lockfile
bun run dev   # 开发模式默认管理密码：pw
```

详见 [docs/development.md](docs/development.md)。

## 镜像与兼容性

- **镜像**：`ghcr.io/geekmus/subgate:latest`（按 `Asia/Shanghai` 日期打标 `YYYY.MM.DD[.N]`）
- **架构**：`linux/amd64`、`linux/arm64`、`linux/386`、`linux/arm/v7`（无 QEMU）
- **浏览器**：Chrome / Edge 94+、Firefox 93+、Safari 15.4+

## 文档

| 文档 | 说明 |
| --- | --- |
| [docs/DEPLOY.md](docs/DEPLOY.md) | 生产部署、Docker Compose / `docker run`、OpenClash Fake-IP、反代与升级回滚 |
| [docs/GUIDE.md](docs/GUIDE.md) | 端口与端点、环境变量、功能配置、管理 API、指标与备份迁移 |
| [docs/EXCHANGE.md](docs/EXCHANGE.md) | 原生转换、私有回读、凭证迁移、API 与排错（[English](docs/EXCHANGE.md#english)） |
| [docs/RULE_ENGINE.md](docs/RULE_ENGINE.md) | 规则分层模型、静态删组与动态策略组后处理 |
| [docs/operations.md](docs/operations.md) | 镜像发布、容器更新、托管转换器运维与 GitHub Actions |
| [docs/SELF_UPDATE_DRILL.md](docs/SELF_UPDATE_DRILL.md) | 容器自更新真实容器演练清单（成功、回滚、断连与拒绝矩阵） |
| [docs/development.md](docs/development.md) | 本地开发、命令闸门、前端约定与目录结构 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 贡献流程、提交规范与 PR 要求 |
| [SECURITY.md](SECURITY.md) | 安全边界与漏洞报告方式 |

完整索引见 [docs/README.md](docs/README.md)。

## 免责声明与许可

Subgate 为独立实现的网关与控制台，与 `subconverter` 上游及社区镜像维护者无隶属关系。请合规使用，管理端口、数据库与 Docker socket 仅限可信环境。本项目采用 [MIT](LICENSE) 许可，第三方归属见 [NOTICE](NOTICE)。

---

## Star 历史

<a href="https://star-history.com/#geekMus/subgate&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
  </picture>
</a>

---

<div align="center">

**如果这个项目对你有帮助，欢迎点个 Star ⭐**

</div>
