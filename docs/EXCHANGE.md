# 原生转换、私有回读与凭证迁移

[English](#english) · [部署边界](DEPLOY.md) · [配置与备份](GUIDE.md)

## 内网与公网能力报告

先区分两条路径：**客户端能否访问网关**，以及**网关能否把转换数据送到后端**。下表以本地 Subgate A 没有公网入站、客户端能通过局域网或 VPN 访问 A 为前提。公网 Subgate B 需要开放原生服务，且 B 能调用自己的可信私有转换器。仅把两个服务部署在同一台公网机器上，不代表 A 已经选择了 B 的原生接口。

| 请求 | 内网：A → 可信 Subconverter | 公网：A → Subgate B → B 的私有 Subconverter | 公网：A 直接 → 普通 Subconverter |
| --- | --- | --- | --- |
| 普通 `/sub`，未开启脱敏且无内部规则 | 传统转发 | 传统转发，取决于 B 的开放策略 | 传统转发，受远端支持范围限制 |
| 节点脱敏 | 开启后通过私有回读传递假节点 | 原生 v1 经 HTTPS 提交假节点 | 无法回连 A 时不支持 |
| 无规则聚合、显式 `raw=1` | A 本地直出 | A 本地直出 | A 本地直出 |
| 带规则聚合 | 私有回读；保护真实字段需开启脱敏 | 仅可安全封装并验证的规则快照 | 无法回连 A 时不支持 |
| 本地已发布动态规则 | 可读取任务级 INI，依赖须可达 | 仅限 v1 安全子集；不发送管理配置 | 无法读取本地快照，不支持 |
| 按真实节点执行地区分组、策略组清理、额外规则与 DNS 防泄露 | A 对支持的 Clash 系结果执行 | A 验证并还原后执行；B 不重复套用自身策略 | 不能据此实现 A 的动态规则 |
| 普通远程 `config` | 转换器必须能获取 | 普通转发按对端能力；原生 v1 不接受任意 `config` URL | 可用于普通转发，须由远端支持并可达 |

- **本地直出**支持 Clash/Mihomo YAML、Sing-box JSON、Base64 和 URI。无需远程转换器，不表示订阅源刷新或外部规则下载可以离线。选择了规则却不满足条件时，不自动改成 `raw=1`。
- **公网部署两项服务**：A 应指向 B 的 HTTPS 入口；B 与 Subconverter 复用已有内网。生产镜像声明 `27100/tcp`、`27101/tcp`、`27104/tcp`，只反代 B 的 `27100`。`27101` 仅限管理，`27104` 和转换器端口无需发布到公网。参见[部署端口](DEPLOY.md)。
- **客户端直接使用公网 B**：B 既是入口又是规则管理方。若 B 与它的转换器内网互通，B 本地的脱敏与动态规则按表中“内网”列工作；此时原始链接由 B 处理，不具备由 A 在发送前脱敏的隐私边界。
- **目标格式和授权**：动态规则后处理及原生 v1 限 Clash、Mihomo、ClashR；普通转发的输出格式取决于实际转换器。原生接口支持公开、独立凭证、停用三种模式；不自动给传统 `/sub` 加上相同访问限制。

## 选哪种方式

普通客户端仍使用 `/sub`。需要交换脱敏订阅、聚合转换内容或内部规则时，在「转换 → 后端池 → 交换能力」选择传输方式。**传输方式不等于脱敏开关**：不需要交换的普通请求仍走传统转发；只改后端模式不会自动保护这些请求。

| 方式 | 适用场景 | 数据流向 |
| --- | --- | --- |
| `private_pull` 私有回读 | 可信本机、局域网或托管转换器 | 后端回读网关临时资源。启用脱敏时回读假订阅；未启用时，聚合内容可能含真实节点，内部规则转换也可保留原订阅 URL。 |
| `native_push` 原生推送 | 主地址为 HTTPS 且支持 v1 的另一台 Subgate | 发送端生成脱敏节点快照和可选的安全规则快照，经 HTTPS 推送一跳。接收端只能交给其私有回读后端，不能继续原生转发。还原映射留在发送端。 |
| `legacy` 仅传统 | 只需普通转换的后端 | 不具备私有回读或原生快照能力，不作为交换失败的降级路径。 |
| `auto` 自动（默认） | 先按后端配置判断 | 托管、有内部地址、主地址为私网 IP 或内部名称时优先私有回读；其余 HTTPS 地址检测原生能力，其他地址走传统。仅能访问 `/version` 不代表支持 v1。 |

**旧站迁移**：建议清空「安全 → 节点脱敏 → 旧版兼容回调地址」并保存，同时移除 `NODE_MASK_PUBLIC_BASE_URL` 初始值。仅当显式设置 `nodeMaskPublicBaseUrl`（后端字段 `node_mask_public_base_url`）、候选后端非空且全部显式设为 `legacy`，普通 `/sub` 脱敏才可使用旧公开回调。聚合或内部规则不适用；私有回读或原生推送失败不会自动公开回调、改发真实订阅或改用 `data:` URI。

## 配置私有回读

1. 网关启动时绑定 `EXCHANGE_HOST:EXCHANGE_PORT`，默认 `127.0.0.1:27104`，Docker 容器默认 `0.0.0.0:27104`。复用已有可信网络，**不要发布此端口**。同机不同容器的回环地址互不相通。
2. 优先使用该后端的 `callbackBase`，其次是全局 `NODE_MASK_INTERNAL_BASE_URL`。两者均空时，使用具体监听地址；监听所有接口时按到所选后端的路由自动选择网关实际私有 IP 和监听端口。显式基址必须是后端可达的内网 HTTP(S) 地址，不能带账号、路径、查询或片段；直连内置监听用 HTTP。不要用展示用的 `PUBLIC_BASE_URL`。
3. 保存后点「检测能力」。私有探测用测试节点和测试规则验证回读与输出。后端内部地址优先于主地址，解析结果必须都是私网或回环地址；网关以实际连接来源 IP 校验回读。跨网络代理或 NAT 改写来源可能导致失败。

私有端口仅提供 `GET /__sg/f/{id}` 和 `HEAD`，响应 `no-store`。每个资源最多读取 6 次（含 HEAD），有效期不超过本次尝试预算且最长 120 秒，尝试结束或取消时释放。全进程暂存上限 256 项、32 MiB。来源不符、过期或超次返回 404。不要保存或复用这些地址。

## 开通原生服务与轮换凭证

1. **接收端**先准备启用且未排空的私有回读后端。在「系统 → 公开服务配置 → 更多设置」保存「订阅转换接口」总开关。关闭时能力查询和提交均返回 404，凭证无法绕过；带有效规则的聚合转换也需要总开关，原始聚合另受聚合服务开关控制。
2. 在同页「原生转换服务」选择 `public`（允许匿名或有效凭证）、`credential`（提交须持凭证）或 `disabled`（关闭）。首次初始化按已存总开关设为 `public` 或 `disabled`，未设置总开关时默认 `public`。此后单独保存，重新开启总开关不会重置模式。**原生凭证不会保护传统 `/sub`**。
3. 接收端按调用方创建独立凭证，指定名称、每分钟上限和有效天数（留空不过期）。原文只返回一次，立即安全保存。**发送端**在对应 HTTPS 后端的「交换能力」填写原生推送出站凭证，保存后检测。不要复用管理密码、普通后端 Token 或订阅凭证，不要把凭证放在 URL 中。
4. 轮换时先签发新凭证，更新发送端，用受控样本完成一次实际转换，再停用并撤销旧凭证。检测能力不会用凭证试转，`lastUsedAt` 只表示通过凭证检查，不代表转换成功。停用可恢复；启用不续期，撤销不可恢复。后端主地址变更后须重新核对目标并更新或清除旧出站凭证。

匿名按规范化 IP 每 60 秒最多 30 次，认证请求按凭证独立计数（1–10000 次/分钟）。两类各共享 8 个并发名额，仍受通用 IP 限流和 IP/CIDR/UA 防护约束。即使在公开模式，显式无效、重复、已停用或过期的凭证也会被拒绝，不转匿名。

## v1 API

- `GET /api/exchange/v1/capabilities`：服务开启时无需凭证，返回 `protocol`（`subgate`）、`version`（`1`）、`access`、`targets`、`ruleSnapshot`、`maxBytes`、`ready`。`ready` 只表示存在候选执行端，不保证每条规则或每次请求成功。
- `POST /api/exchange/v1/convert`：使用 `Content-Type: application/json`，不带查询参数或 `Content-Encoding`。使用凭证时只发送一个 `Authorization: Bearer <凭证>` 头。成功返回 `200 text/plain; charset=utf-8`、`Cache-Control: no-store`，内容仍为待发送方校验和还原的转换结果，不是最终订阅。

| JSON 字段 | 要求 |
| --- | --- |
| `version` / `target` | 数字 `1`；目标仅 `clash`、`mihomo`、`clashr`。 |
| `sources` | 1–16 个由网关生成的规范化脱敏 YAML 字符串，仅含 `proxies`；总计 ≤ 8 MiB、≤ 3000 个节点。不能传真实订阅、URL、任意 YAML 或脚本。 |
| `options` | 字符串映射，可为空对象。仅允许 `emoji`、`udp`、`xudp`、`tfo`、`scv`、`fdn`、`append_type`、`tls13`、`sort`、`new_name`、`clash.doh`、`expand`、`list`、`insert`，取值为字符串 `true`、`false`、`1`、`0`，不允许开启 `insert`。 |
| `rule` | 可省略或为 `null`；有值时为网关生成的 `{sha256, rules}` 结构化快照，不是 `config` URL 或原始 INI。摘要用于校验内容，不代替认证。 |

请求体最多 16 MiB，全局在途正文预算 32 MiB（未声明长度按 16 MiB 预留），读取预算 10 秒；接收端执行预算取路由总超时与 30 秒的较小值，读取转换结果最多 16 MiB。只接受白名单内的字段与可验证输出：允许筛选、重排节点，不允许添加、复制或改写节点字段。未带规则时发送端仅保留核验后的节点；带规则时还要核对组成员和规则顺序，按本地快照重建后再还原。即使参数本身合法，转换器改写字段也可能导致结果被拒绝。

### 安全规则子集

只处理可解析的 `[custom]` 基座，包括受限 `ruleset`、`custom_proxy_group`、`enable_rule_generator`、`overwrite_original_rules` 和 `clash_rule_base`。支持部分内联规则（如 `DOMAIN-SUFFIX`、`IP-CIDR`、`FINAL`）、基本选择器与指定测速地址；不接受任意正则、模板、脚本、外部提供者或任意远程 `config`。远端仅看到节点别名，名称选择器临时替换为通配项；本地还原名称后按原快照重算成员及地区标识，再执行动态后处理。

带外部依赖时，发送端只从 `https://raw.githubusercontent.com/` 或 `https://cdn.jsdelivr.net/gh/` 的合规公开仓库路径读取静态 `.list` / `.txt` 与受限 `.yaml` / `.yml` 基座，不接受查询串、片段或重定向到其他地址。最多 64 个依赖，每个列表 ≤ 2 MiB、基座 ≤ 64 KiB、合计 ≤ 6 MiB。接收端不按提交者给出的 URL 下载。安全校验同样适用于持证请求；预设、第三方后端和完整 subconverter 参数集不保证兼容。

## 管理 API

以下路径均在管理端口，使用[管理员认证](GUIDE.md)，不能用原生转换凭证替代。时间戳为 Unix 毫秒。

| 方法与路径 | 请求或响应 |
| --- | --- |
| `GET /api/admin/exchange` | `{mode, credentials}`；列表仅含 `id`、`name`、`enabled`、`expiresAt`、`rpm`、`lastUsedAt`、`createdAt`。 |
| `PUT /api/admin/exchange` | 例如 `{"mode":"credential"}`，只更新原生模式。 |
| `POST /api/admin/exchange/credentials` | `{name, rpm, expiresAt}`；名称去空白后 1–64 字符，无控制字符；过期时间须在未来，省略或 `null` 表示永不过期。只在创建时返回 `{token}`。 |
| `PUT /api/admin/exchange/credentials/{id}` / `DELETE /api/admin/exchange/credentials/{id}` | PUT 传 `{"enabled":false}` 或 `{"enabled":true}` 切换状态；DELETE 永久撤销。 |
| `GET /api/admin/exchange/backends` | `items` 含 `id`、`mode`、`callbackBase`、`hasCredential`、`transport`、`mask`、`ruleSnapshot`、`reason`、`checkedAt`。检测结果约 5 分钟有效，`unknown` 表示尚无有效结果。 |
| `PUT /api/admin/exchange/backends/{id}` | `{mode, callbackBase, credential}`；省略或留空 `callbackBase` 取消后端覆盖；省略 `credential` 保留，空字符串清除，非空须为最多 512 个不含空格的可见 ASCII 字符且后端主地址为 HTTPS。 |
| `POST /api/admin/exchange/backends/{id}/probe` | 强制检测。`{"ok":true}` 仅表示检测完成，重新读取后端列表查看能力与原因。 |

## 错误排查

交换业务错误示例（JSON，`X-Request-ID` 与 `requestId` 一致）：

```json
{
  "status": 503,
  "code": "service_unavailable",
  "reason": "callback_unreachable",
  "error": "Conversion service is temporarily unavailable.",
  "retryable": true,
  "requestId": "00000000000000000000000000000000"
}
```

| 状态及常见 `reason` | 处理 |
| --- | --- |
| 400 `invalid_payload` / 413 `payload_too_large` | 检查内容类型、规范快照、字段与大小；减少源、节点或依赖。 |
| 401 `credential_required` / 403 `access_denied` | 检查唯一 Bearer 头、有效期、启用状态和 IP / UA 防护。 |
| 404 `service_disabled` | 检查已保存的总开关及原生模式。 |
| 422 `target_unsupported` / `backend_capability_missing` / `rule_snapshot_unsupported` / `rule_dependency_unsupported` | 检查目标、后端能力、规则与依赖；精简为安全子集或使用兼容的可信私有后端。 |
| 429 `rate_limited` / 503 `capacity_exhausted` | 降低请求频率或并发；仅在 `retryable` 为真时退避，优先遵循 `Retry-After`。 |
| 503 `callback_unreachable` / `backend_unavailable` / 504 `backend_timeout` | 检查实际私网路由、回读来源、后端就绪与超时预算，再检测能力。 |
| 503 `backend_auth_required` | 核对远端签发的出站凭证和 HTTPS 目标；不要只按 503 自动重试。 |
| 502 `conversion_result_invalid` / `mask_restore_failed` / `rule_postprocess_failed` | 输出、还原或规则后处理未通过核验。用最小测试样本检查转换器是否改写节点、组或规则，不要切换到明文重发。 |

## English

**Network capability summary.** A client may reach its local Subgate A over LAN or VPN. Unruled aggregates and explicit `raw=1` are generated by A (Clash/Mihomo, Sing-box, Base64 or URI). For masking and local rules, A can use a trusted private converter or submit supported snapshots to an HTTPS Subgate B that has its own private converter. A restores and postprocesses; B only executes. A plain Internet-facing Subconverter cannot pull snapshots from an unreachable A. If clients use B directly, B handles their original URLs and its own private converter follows the private-pull model. Only reverse proxy B's user listener; never publish all exposed ports with `-P`.

**Choose a transport.** Clients still use `/sub`. Exchange applies to masking, converted aggregates and internal rules. The backend transport is not a global masking switch: ordinary forwarding can still expose the original subscription to its backend. In the backend pool, open **Exchange**, save the transfer mode and then select **Check capabilities**.

- **Private pull** uses a trusted local converter. Reuse the existing LAN or Docker network. `EXCHANGE_HOST` defaults to `127.0.0.1` outside Docker and `0.0.0.0` in Docker; `EXCHANGE_PORT` defaults to `27104`. Never publish or publicly proxy this port. The backend's `callbackBase` takes precedence over `NODE_MASK_INTERNAL_BASE_URL`; otherwise the gateway uses its bound address or the actual private source IP on the route to that backend. Do not use the display URL or another container's loopback address. Temporary reads are bound to the backend peer IP, so check NAT and routing on `callback_unreachable`.
- **Native push** sends masked snapshots over HTTPS to one compatible Subgate receiver. The receiver must have a private-pull executor and cannot relay the request to another native endpoint. The origin verifies output and restores real values locally. No automatic public callback, unmasked retry or `data:` URI fallback is provided.
- **Migration:** clear the saved legacy callback URL and remove `NODE_MASK_PUBLIC_BASE_URL`. Only ordinary masked requests without an aggregate or internal rule can use an explicitly configured old callback, and only when every eligible backend is explicitly set to `legacy`.

**Access and credentials.** The saved conversion API master switch controls both v1 endpoints. At first initialization an enabled or unset switch seeds `public`; a closed switch seeds `disabled`. Reopening the switch does not reset this choice. In **Native conversion service**, choose `public`, `credential` or `disabled`. This does not protect legacy `/sub`. In credential mode, issue a separate credential on the receiver, copy it once and save it as the outbound credential for the sender's HTTPS backend. Do not reuse an admin or legacy backend token. Test a conversion before revoking the old credential: discovery does not authenticate a conversion. Recheck credentials after a backend URL change. Back up SQLite, `db.key` and any configured `SUBGATE_SECRET_KEY`; `exchange_credentials` stores only inbound digests and metadata, while `settings` holds `exchangeMode` and `exchangeBackendSettings` with encrypted outbound credentials.

**Admin API.** Use admin authentication on the admin port. `GET` / `PUT /api/admin/exchange` lists settings or changes the mode. `POST /api/admin/exchange/credentials` issues a credential; `PUT` or `DELETE` on `.../credentials/{id}` toggles or revokes it. List backend capabilities with `GET /api/admin/exchange/backends`, update `.../backends/{id}` with `PUT`, then `POST` to `.../backends/{id}/probe` and read the list again for results. Omit `credential` to retain it; send an empty string to clear it.

**API and limits.** `GET /api/exchange/v1/capabilities` reports readiness and supported targets without credentials when enabled. `POST /api/exchange/v1/convert` takes uncompressed JSON with `version: 1`, `target`, canonical masked `sources`, string-valued `options` and an optional safe `rule` snapshot. Use one `Authorization: Bearer <credential>` header when required. Invalid credentials never fall back to anonymous access. Anonymous requests are limited to 30/min per IP; each credential has its own 1–10000/min limit. Each lane shares eight concurrent slots. General IP and user-agent controls still apply.

The in-flight request body budget is 32 MiB. Name filters are reapplied locally after restoring aliases. Only verifiable Clash, Mihomo and ClashR snapshots are supported: up to 16 sources, 3000 nodes, 8 MiB of source data and a 16 MiB request. Do not send real subscriptions, arbitrary URLs, scripts or raw INI. The sender resolves allowlisted public rule dependencies; credentials do not relax validation. Not all parameters, rules or third-party converters are compatible. A successful response is masked plain text, not a ready-to-use subscription. For failures, retain `requestId` and `reason`, never credentials or temporary URLs. Retry only when `retryable` is true, respecting `Retry-After` when present.
