# 使用与配置指南

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时生效；首次登录后请立即修改）。

## 1. 端口与端点

- **公网端口**（默认 `0.0.0.0:27100`）：仅提供公开服务；`/admin`、`/api/admin/*`、`/metrics`、`/readconf` 等管理路径一律返回 404/403。
- **管理端口**（默认 `127.0.0.1:27101`）：提供 `/admin/` 控制台、`/api/admin/*` 与 `/metrics`。
- **私有回读端口**（默认 `27104`）：仅 `GET / HEAD /__sg/f/{id}` 读取请求级临时资源，绑定后端实际来源 IP，不发布、不反代到公网。

| 公开路径 | 方法 | 说明 |
| --- | --- | --- |
| `/sub` | GET / HEAD | 订阅转换入口 |
| `/convert`、`/getprofile`、`/getruleset`、`/render`、`/sub2clashr`、`/surge2clash`、`/qx-rewrite`、`/qx-script` | GET | subconverter 兼容路径 |
| `/d/<code>` | GET / HEAD | 短链跳转（公开创建仅限 `/sub?...`，管理端同时支持 `/agg/<token>`） |
| `/agg/<token>` | GET / HEAD | 私有聚合订阅（按 UA 自动识别格式，默认禁止浏览器访问，支持 `?target=`、`?format=`、`?config=`、`?raw=1` 及 `?target=surge&ver=5`） |
| `/rules/<id>.ini` | GET / HEAD | 开启分享的已发布分流规则，静态 INI 按顺序保留规则集 URL，支持 ETag / 304 |
| `/rulesets/<id>.list`、`/rulesets/<id>.yaml` | GET / HEAD | 公开规则集的完整正文或 Clash YAML，支持 ETag / 304 |
| `/rulesets/<id>.classical.list` | GET / HEAD | 从已公开的域名或 IP 规则集实时生成 Subconverter 通用列表 |
| `/__sg/rules/<id>.ini`、`/__sg/rules/<id>--dev.ini` | GET / HEAD | 已发布规则的静态 INI（稳定版 / 开发版；ETag / 304；仅在被公开配置或聚合分组引用时可访问） |
| `/api/exchange/v2/capabilities` | GET | 原生转换目标、访问模式、大小、就绪状态及 `canonical-nodes` 等特性 |
| `/api/exchange/v2/convert` | POST | 接收规范化匿名节点，返回匿名 ID 顺序；不接受原始订阅 URL 或规则正文，见 [EXCHANGE.md](EXCHANGE.md) |
| `/`、`/ui/*` | GET | 公开转换页（后台可关闭） |
| `/api/public/config`、`/api/public/project-rules`、`/api/public/short-links`、`/api/public/preview` | GET / POST | 公开页配置、项目规则稳定版清单、短链创建与订阅快检 |
| `/api/public/preflight` | POST | 同源 JSON `{path:"/sub", query:"已编码的查询串"}`，最大查询串 16 KiB，每 IP 每分钟 30 次；不拉取订阅源 |
| `/api/public/rules/inspect/sources`、`/api/public/rules/inspect` | GET / POST | 公开页规则检验（每分钟限流 20 次） |
| `/version`、`/healthz` | GET | 版本与健康检查 |

后台「公开服务配置」可独立开关公开页、转换接口、短链与聚合订阅，关闭后对应入口返回 404，数据保留。已保存的「订阅转换接口」也是原生转换服务总开关；原生模式和凭证单独保存，不会给传统 `/sub` 加上凭证校验。

聚合分组、导出、统计和短链使用已配置的公开访问地址，包括显式填写的 `localhost`、`127.0.0.1` 或 `[::1]`。仅在留空时，后台使用当前浏览器的协议和主机名，加上 `GET /api/admin/settings` 只读响应头 `X-Subgate-Public-Port` 提供的用户端口 `PORT`，不会把管理端口或 Vite 端口拼入链接。公开页使用当前对外源站（开发模式下 `/api/public/config` 也提供用户端口）。未配置地址时，本站规则使用相对路径。推算的地址不回写设置，不参与服务端回调地址选择。反代域名或对外端口与此不同的，请配置真实公开服务地址。

公开页读取 `GET /api/public/config`，生成长链、短链、预览或快捷导入前必须调用 `POST /api/public/preflight`。成功返回 `{ok:true, target, transport}`，不保证源站可达、规则依赖可下载或实际输出一定可表示。缺少配置字段、接口离线或响应异常不能绕过预检。完整配置需要分流规则，未指定时使用站点默认规则或第一条有效规则。选择标有「仅节点」的格式或开启「仅输出节点信息」后，不校验也不发送规则，切回完整配置可继续使用原来的选择。预设和反解析链接遵循相同逻辑。Mellow 不支持列表模式。自动判断会按实际下载客户端决定是否应用规则。详见[输出格式和预检](EXCHANGE.md#公开页预检与聚合)。

所有非 HTML 的公开错误响应以及全部 `/api/public/*` 接口错误均统一返回英文结构化 JSON（`Content-Type: application/json; charset=utf-8`、`Cache-Control: no-store`）：

```json
{
  "code": "not_found",
  "error": "Resource not found.",
  "status": 404
}
```

原生转换的业务错误还包含 `reason`、`retryable` 和 `requestId`（同 `X-Request-ID`），示例及处理方式见 [EXCHANGE.md](EXCHANGE.md)。

浏览器通过 `Accept: text/html` 访问错误页面时默认返回英文页面（传入 `Accept-Language: zh-CN` 时返回中文）；公开前端会按稳定的 `code` 字段自动映射当前界面语言。

## 2. 环境变量

可在后台保存的 SQLite 设置优先于环境变量。监听地址与端口等进程参数每次启动时读取；网络代理等仅在后台配置。

| 分组 | 变量 | 默认值 | 说明 |
| --- | --- | --- | --- |
| 基础 | `HOST` / `PORT` | `0.0.0.0` / `27100` | 公网监听地址与端口 |
| | `ADMIN_HOST` / `ADMIN_PORT` | `127.0.0.1` / `27101` | 管理监听地址与端口（镜像内 `0.0.0.0`，建议回环映射） |
| | `EXCHANGE_HOST` / `EXCHANGE_PORT` | `127.0.0.1` / `27104` | 回读监听，Docker 容器默认 `0.0.0.0`，不要发布端口 |
| | `EXCHANGE_INSERT_FILE` | 空（关闭） | A 启动时读取一次的管理员普通订阅文件，非空且 ≤ 1 MiB；所有可用插入功能的用户均可获得节点，勿放私人节点。未配置时受保护的转换或本地任务请求 `insert=true` 返回 422 `insert_unavailable` |
| | `DATA_DIR` / `DB_PATH` | `data` / `<DATA_DIR>/subgate.db` | 数据目录与 SQLite 路径（支持 `:memory:`） |
| | `ADMIN_PASSWORD` | 无 | 初始密码（未设时 release 为 `password`，debug 为 `pw`）；数据库密码优先 |
| | `SESSION_TTL_HOURS` | `168` | 后台管理登录会话有效期（小时，控制 `sg_session`） |
| | `UPSTREAM_TIMEOUT_MS` | `35000` | 上游总等待超时（毫秒，1000–120000） |
| | `CLEANUP_INTERVAL_SEC` | `3600` | 日志清理巡检间隔（秒） |
| | `REDIRECT_ROOT_TO_ADMIN` | `true` | 管理口 `/` 是否跳转 `/admin/` |
| | `SUBGATE_SECRET_KEY` | 无 | 加密后端 Token、原生出站凭证与 TOTP 密钥（未设时由 `db.key` 兜底；设置后勿更换） |
| | `TZ` | `Asia/Shanghai` | 时区 |
| 防护 | `RATE_LIMIT_ENABLED` / `MAX` / `WINDOW_SEC` | `true` / `60` / `60` | 按 IP 限流 |
| | `AUTO_BAN_ENABLED` / `THRESHOLD` / `DURATION_MIN` | `false` / `120` / `60` | 自动封禁 |
| | `SUB_ID_RATE_LIMIT_ENABLED` / `MAX` / `WINDOW_SEC` | `false` / `120` / `60` | 按订阅 ID 限流 |
| | `LOG_RETENTION_DAYS` / `LOG_MAX_ROWS` | `30` / `200000` | 日志保留天数与行数上限 |
| 规则与地区 | `GEO_MODE` / `GEO_LOCAL_DB_PATH` | `online` / 空 | 归属地模式（`online`/`local`/`auto`/`off`）与 MMDB 路径 |
| | `REGION_POLICY_GEO_FALLBACK` | `true` | 是否查询服务器 IP 归属地。关闭查询或设置 `GEO_MODE=off` 时，IP 分组采用兜底设置，标注入口保留原名，地区编号使用通用名称 |
| | `REGION_PRIORITY` | 空 | 动态地区组 ISO2 优先级列表 |
| | `PROJECT_RULES_ENABLED` / `SOURCE` / `CUSTOM_BASE_URL` | `true` / `auto` / 空 | 项目规则目录开关、来源（`auto`/`custom`；兼容旧值 `mirror`/`self_hosted` 归一为 `auto`）与自定义基址 |
| | `PROJECT_RULES_INCLUDE_TEST` / `TTL_SECS` | `true` / `1800` | 是否拉取 `dev` 开发通道与清单缓存 TTL（秒，60–86400） |
| | `REMOTE_CONFIG_PRESET_RAW_BASE` | 仓库 RAW 基址 | 公开服务配置预设（`cm-acl-rule-configs.json`）的仓库 RAW 基址覆盖 |
| | `BUILTIN_RULES_ENABLED` / `BUILTIN_FETCH_MODE` | `true` / `auto` | 内置规则开关与拉取模式（`auto`/`self_hosted`/`mirror`） |
| 其它 | `PUBLIC_BASE_URL` / `VERSION_PROVIDER` | 空 | 对外展示/分享基址与页脚版权名 |
| | `NODE_MASK_ENABLED` | `true` | 未保存此项时默认开启；后台已保存的开关优先。普通第三方转换器需要显式关闭脱敏，可能收到原始订阅地址；原生转换始终脱敏 |
| | `NODE_MASK_INTERNAL_BASE_URL` | 空 | 私有回读全局基址；后端 `callbackBase` 优先，两者均空则自动选择。`PUBLIC_BASE_URL` 不参与回读 |
| | `SSRF_ALLOW_PRIVATE_NETWORKS` / `SUBGATE_ALLOW_FAKE_IP` | `false` / `true` | 允许服务端抓取回环/私网（元数据与链路本地始终禁止）；是否允许域名解析出 Fake-IP |
| | `DOCKER_API_URL` / `DOCKER_HOST` / `DOCKER_NETWORK` | 空 | Docker 端点与容器网络（已挂载 socket 时优先；`docker-socket-proxy` 仅走内网，勿在 URL 中嵌入明文凭据） |
| | `CONVERTER_AUTO_UPDATE_CHECK_SEC` | `60` | 托管转换器自动更新检查间隔（秒） |
| | `SUBGATE_GITHUB_TOKEN` | 空 | 可选只读 Token：仅在后端拉取 GitHub Releases 更新内容时作为 `Authorization: Bearer` 提高速率限制；不落库、不进日志 |

## 3. 后台功能一览

| 分组 | 页面 | 核心能力 |
| --- | --- | --- |
| 监控 | 运行概览 / 请求日志 | 趋势统计、缓存命中、实时日志（SSE）、详情与一键拉黑 |
| 订阅 | 订阅统计 / 订阅源 / 聚合分组 | 按订阅汇总流量/到期；管理订阅源（内网地址优先、失败重试、代码视图抓取日志、节点查看）与聚合分组（地区重命名、隐藏流量/到期、禁止浏览器访问、规则覆盖、访问上限、统计与代码视图订阅日志及 JSON 导出） |
| 转换 | 后端池 / 托管转换器 / 规则管理 | 按权重分配、低延迟优先、按来源固定、试用后端、故障转移、自动暂停与权重建议；Docker 转换器全生命周期与代码视图日志；规则编排、统一导入导出、检验、版本历史与回滚 |
| 安全 | 防护与日志 / 黑名单 / 节点脱敏 | 限流、自动封禁、可信代理、日志保留；六类黑名单；脱敏任务明细与还原校验 |
| 系统 | 网络设置 / 公开服务配置 / 短链管理 / 安全与维护 | 出站代理（直连/系统/代理）与出口检测；品牌、默认命名与规则配置导入导出（支持仓库 RAW 预设下拉）；短链（含访问上限）；密码/TOTP/配置导入导出/存储清理/系统自检/版本 |

**常用细节**：

- **后端池**按所选方式分配请求。「按来源固定」和「试用后端」都使用「来源识别方式」判断哪些请求属于同一来源。遇到可重试的错误时，网关会尝试其他可用后端。请求日志中「故障转移 · 尝试 2 次」包括首次请求和一次重试。
- **字段帮助**支持悬停查看或点按问号固定。策略组的「故障转移」按顺序选择首个可用节点。「兜底规则」决定未命中其他分流规则的请求去向。订阅源的「客户端标识」对应拉取订阅时发送的 `User-Agent` 请求头。
- **默认订阅命名**：模板默认 `{date}-{time}`（`Asia/Shanghai` 实时计算，可选 `{brand}` 占位符），可在「公开服务配置 → 站点品牌」修改；订阅响应不附加扩展名，统一写入 `content-disposition` 与 `profile-title`，聚合分组直接使用分组名。
- **规则管理**首次部署时提供分流规则 `cm-online-full-cf` 和规则集 `cn-game-cdn-direct`。两页都可从项目预设、远程地址或本地文件导入。分流规则支持静态 INI 和 Subgate JSON 备份，导入后打开草稿。预设会自动补齐缺失的同版本规则集。在「规则集」页签可查看远程和本地引用。添加本地规则集时按名称或 ID 选择，点击已添加的名称可更换，点击旁边的 INI 地址可复制。「动态」集中管理网关转换策略。导入规则集时可选类型或自动识别，导入后打开正文编辑器。发布后可单独开启分享。直链依赖的规则集可在同一弹窗中逐个开启分享，再返回分流规则复制链接。分流 INI 中的规则集地址优先使用 `PUBLIC_BASE_URL`，留空时使用请求的公网来源。新建或导入的自定义规则集可按需开启分享。导出支持 Subconverter INI、Clash / Mihomo YAML、Subgate JSON 备份。CM/ACL 静态包可在「公开服务配置 → 导入规则配置」选择。详见 [RULE_ENGINE.md](RULE_ENGINE.md) 和[预设维护指南](../rules/README.md)。
- **公开页高级设置**默认只勾选「Clash 新字段名」。选择「自动判断客户端」时，链接会保留该选项，下载时仅对 Clash 系列输出生效。旧客户端可取消勾选。解析链接和应用本地预设时沿用已保存的选择，重置后恢复默认值。
- **公开页快检与本地预设**：生成前可「先检查」上游连通性、节点数、协议分布、策略组/规则数与样本；结果只在本页展示，不落库。预设与最近记录仅保存在浏览器 localStorage，不包含订阅源链接。
- **规则版本历史**：每次发布或恢复前自动保存快照，每个规则最多保留 20 版；可查看行级差异并恢复为草稿，恢复后需重新发布。
- **OpenClash / Mihomo 代理提供者**：更新整份订阅后，可在支持 `Inline` 的面板查看与最终节点列表一致的集合。聚合使用公开分组名，普通订阅使用 `filename` 或 `Subgate`。若下载器使用通用 UA，请显式使用 `target=mihomo`。集合不含上游订阅地址，不能单独远程更新；流量、到期时间仍由订阅响应头提供，不保证在仅展示 HTTP 提供者的面板中显示。
- **聚合导出**：默认按客户端和分组规则处理。无规则可直接输出 Clash/Mihomo、Sing-box、Base64 或 URI；仅节点用 `?target=base64&raw=1` 或 `?target=uri&raw=1`。单协议节点可选 `ss`、`sssub`、`ssr`、`ssd`、`trojan`、`v2ray`。扩展客户端如 `?target=surge&ver=5` 可不选规则，但仍需转换服务。`/agg` 由后端在访问时复核，不把聚合链接提交到 `/sub` 预检。
- **访问上限**：短链与聚合分组可设置最大访问次数（留空不限）；达到上限返回 410，停用或过期优先返回 404。
- **公开页把聚合分组作为来源**：本站直链及直达分组的本站短链不经网络，预检和预览不计次，使用本站内网地址也无需开启 `SSRF_ALLOW_PRIVATE_NETWORKS`。跨站请用 A 的聚合直链，遵循 B 的出站策略，默认拒绝内网地址。预检不拉取，远端预览和下载会消耗 A 的配额。详见[公开页预检与聚合](EXCHANGE.md#公开页预检与聚合)。
- **系统自检**：安全与维护页可一键检查数据库/密钥、存储、后端池、托管转换器、出站、聚合、短链、规则与公网端点；不可用项自动跳过，不输出 URL、token 或密钥。
- **数据加密**：订阅地址（含订阅源抓取日志）与上游后端 Token 通过 `db.key`（AES-256-GCM）加密落库；已登录管理端直接显示完整明文。
- **内存缓存**：仅缓存成功结果，支持并发请求合并与全池失败旧缓存回退；响应头带 `x-subgate-cache` 与 `x-subgate-attempts`。
- **托管转换器（仅 Docker）**：内置社区增强版 `asdlokj1qpi23/subconverter`，支持蓝绿更新、一键回滚与容器级网络/挂载/DNS/Hosts 配置。
- **版本检测与容器自更新（版本信息弹窗）**：点击侧边栏版本号即可检查更新、打开更新日志并一键升级官方镜像（`ghcr.io/geekmus/subgate`）。「有更新」优先按官方标签通道比对本地镜像摘要（`RepoDigests`，空时用上次自更新历史摘要补偿）与远端 GHCR manifest `Docker-Content-Digest`（与 DPanel 同语义），拿不到 Docker、非官方通道或远端摘要缺失时自动回退版本号比对并在响应/弹窗标明判据与原因。更新说明由发布工作流按 Conventional Commits 纯确定性生成（Git Tag、Release 与镜像版本严格一一对应，并附带多架构 `sha256` 摘要与提交链接），由后端缓存（内存 + SQLite + ETag 条件请求，10 分钟 TTL），前端零 `v-html` 安全渲染；版本信息弹窗内仅保留精简的单行「更新日志」入口（仅在存在待更新且含破坏性变更时提示徽章），完整阅读由独立更新日志弹窗承担，支持范围标签（待更新 / 本次升级 / 全部版本）、单版文档视图（含概览卡、分类快速跳转胶囊与桌面端滚动联动目录）以及多版本「按版本 / 合并总览」切换（含左侧版本列表或移动端横向版本条）。点击「更新容器」确认前会按需懒加载待更新说明、单独置顶破坏性变更（拆分为标题与补充说明）并汇总其余变更分类数量；从旧版本升级重启后顶部会展示克制的提醒条，点击可直接打开本次升级更新日志，忽略后不再重复提示。自更新支持在线备份、失败自动回滚与手动命令兜底，详见 [DEPLOY.md](DEPLOY.md#5-升级与回滚)。

## 4. 管理 API

认证方式：`POST /api/admin/login` 获取 `sg_session` Cookie；未开启 TOTP 时也可使用 `Authorization: Bearer <管理密码>`（开启 TOTP 后禁止密码 Bearer）。认证失败共用每 IP 5 次/分钟限速。

| 模块 | 主要路径（前缀 `/api/admin/`） |
| --- | --- |
| 认证安全 | `login`、`logout`、`me`、`password`、`security/totp`（`/setup`/`/enable`/`/disable`） |
| 监控日志 | `stats`、`events`（SSE）、`logs`、`logs/{id}`、`logs/storage`、`subscriptions`、`audit`、`storage`（`/cleanup`） |
| 防护与设置 | `blacklist`、`short-links`、`settings`（`/remote-config-import`）、`network/proxy-check`、`node-mask/status`（`/tasks/{id}`） |
| 后端与转换器 | `backends`（`/{id}/probe`、`/weight-suggestions`）、`backend/status`、`routing`、`cache`、`converters/*` |
| 原生转换与交换能力 | `exchange`（GET / PUT）、`exchange/credentials`（POST）、`exchange/credentials/{id}`（PUT / DELETE）、`exchange/backends`（GET）、`exchange/backends/{id}`（PUT）、`exchange/backends/{id}/probe`（POST）；[请求与响应](EXCHANGE.md) |
| 规则中心 | `rules`（`/{id}/publish`、`/{id}/public-config`、`/{id}/export`、`/{id}/revisions`、`/{id}/revisions/{rev_id}`、`/{id}/revisions/{rev_id}/restore`、`/import`、`/restore-preset`、`/sources`、`/parse`、`/validate`、`/preview`、`/inspect`、`/inspect/sources`）、`rule-postprocess/defaults`、`project-rules`（`/refresh`、`/apply`、`/remove`）、`remote-config-presets`（`/{id}`） |
| 聚合订阅 | `aggregation/sources/*`、`aggregation/profiles/*`（含 `nodes`/`stats`/`logs`/`short-links`/`reset-token`） |
| 运维 | `self-check`、`config/export`、`config/import`、`version/check`、`version/notes`、`version/whats-new/ack`、`version/self-update/*`（`capability`/`status`/`start`）、`ip-geo`、`region-diagnostics` |

## 5. 监控指标

- **`/metrics`**（仅管理端口且需认证）：暴露构建信息、运行时间、请求计数（放行/拦截/限流/错误/切换）、缓存指标（命中/未命中/合并/旧缓存）、空节点重试与地区策略指标。

## 6. 数据与备份

持久化数据保存在 `DB_PATH`（SQLite，含 `settings`、`exchange_credentials`、`request_logs`、`backends`、`blacklist`、`short_links`、`agg_sources`、`agg_refresh_logs`、`agg_profiles`、`agg_access_logs`、`converter_instances`、`rule_revisions`、`rule_sets`、`admin_audit`、`admin_remember_tokens`、`ip_geo`）。

`settings` 的 `exchangeMode` 保存原生接收模式，`exchangeBackendSettings` 按后端保存传输方式、回读基址、目标地址与加密的出站凭证。`exchange_credentials` 保存入站凭证的 SHA-256 摘要和元数据，不保存原文。临时回读资源、能力检测结果和请求级还原映射在内存中。迁移请备份数据库，不要仅依赖后台配置导出。

> 备份与迁移时**必须同时保留 `subgate.db` 与同目录的 `db.key`**（及已配置的 `SUBGATE_SECRET_KEY`），否则已加密的订阅地址与 Token 无法解密。

## 7. 已知限制

- 私有回读与公网原生转换共用受保护的转换引擎。A 抓取真实内容、编译规则、核验匿名 ID 顺序回执，在本地执行后处理并渲染。私有执行器和公网 Subgate 只处理匿名节点。普通、不受保护的直接请求可使用传统第三方转换器，可能将源 URL 交给对方；受保护请求绝不降级为明文转发或 `data:` URI。
- A 可只填一台公网 Subgate B 的 HTTPS 主地址并检测 `native_push`，只需出站访问源、规则依赖和 B，无需本地转换器或公网回调。B 可只配置另一台 HTTPS Subgate C。支持 `cascade-v2` 的中继只使用自己的后端与凭证，最多 4 跳，仅末端需要私有执行器。见[能力与限制](EXCHANGE.md)。
- 托管转换器仅支持 Docker，不再支持本地进程模式。
- 公开页可检验已发布且被引用的规则。在报告顶部的「动态策略」查看当前设置和转换效果说明，例如节点如何分组、是否改名、未知地区的兜底组。关闭服务器 IP 定位时，相关策略会附带提示。检验只读取配置，实际分组取决于订阅中的节点和输出格式。展开「规则明细」可搜索已分享的本地规则集地址，地址与分流规则编辑器一致。
- 受保护的转换在 A 的本地规范化配置上执行适用的地区分组、清理、附加规则和 DNS 策略，再渲染目标格式；无法完整表示的策略或节点会报错，不执行任意脚本或模板。传统转发的动态后处理仍限支持的 Clash 系结果。
- 「防 DNS 泄露」与「移除仅含 DIRECT 的策略组」默认开启，可在「规则管理 → 编辑 → 动态」按规则调整。
- 在「动态 → 节点分组与命名」选择「沿用规则」或「按服务器 IP」。例如，原名「日本 01」的节点入口在香港，选择「按服务器 IP」会将它放进香港组。「保留原名」显示原始线路名，「标注入口」显示「🇭🇰 香港入口 · 日本 01」，「地区编号」显示「🇭🇰 香港 01」。保存已发布规则后，刷新客户端订阅即可看到结果。
- 「系统代理」读取进程环境变量代理，不读取 Windows 注册表 / WinHTTP 设置。
