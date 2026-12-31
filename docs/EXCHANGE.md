# 原生转换、私有回读与凭证迁移

[English](#english) · [部署边界](DEPLOY.md) · [配置与备份](GUIDE.md)

## 内网与公网能力报告

先区分**客户端访问 A**与**A 向 B 提交任务**。本地 Subgate A 可以没有公网入站；客户端仍须通过局域网或 VPN 访问 A 的公开页、订阅或短链。要让 A 只配置一个公网后端，按以下顺序操作：

1. 在公网 Subgate B 开启订阅转换与原生服务，配置可信私有转换器或另一台 HTTPS Subgate C。只有末端网关需要能通过已有内网完成私有回读。只在 HTTPS 入口反代 B 的用户端口 `27100`，不公开管理口 `27101`、私有回读口 `27104` 或转换器端口。
2. 在 A「转换 → 后端池」只添加 B 的 HTTPS 主地址，不填内部地址或公网回调。在「交换能力」选择 `native_push`，按需填 B 签发的独立出站凭证并检测；确认协商版本为 `v2`，且目标和特性匹配。建议开启 A 的节点脱敏，清空旧版兼容回调地址。A 不需要再部署一个本地转换器。
3. 客户端使用 A 的 `/sub`、公开页、`/d/<code>` 或 `/agg/<token>`。A 拉取源、处理规则并交付最终结果；B 可在本地执行，也可继续转交匿名节点任务。**若客户端直接使用 B，原始链接由 B 处理**，不是这个隐私边界。

| 请求 | A → 可信私有转换器 | A → 单一公网 Subgate B（原生 v2） | A → 普通公网 Subconverter |
| --- | --- | --- | --- |
| 普通 `/sub`、公开页生成的转换链接与对应短链 | 未启用脱敏且无内部规则时可传统转发 | 受支持的任务由 A 本地处理或脱敏后 HTTPS POST；不把源 URL 交给 B | 传统转发可能暴露原始 URL，不具备 v2 能力 |
| 需要脱敏的远端任务 | 可信转换器私有回读假节点 | 只有执行端的转换器回读该端的临时假节点；不回连 A | 无法回连 A 时不支持 |
| 无规则聚合的本地直出格式 | A 本地直出 | A 本地直出 | A 本地直出 |
| 带规则聚合、已发布动态规则 | 私有回读任务级内容；保护真实字段需开启脱敏 | A 编译规则、按真实名称与来源组装并渲染；不把规则发给 B | 无法回读 A 的本地快照时不支持 |
| 远程 `config` | 传统路径依赖转换器可达性 | A 下载受限的公网 HTTPS INI 并按数据解析；不是任意模板引擎 | 传统路径取决于远端支持范围和可达性 |

无规则聚合可本地直出 Clash/Mihomo YAML、Sing-box JSON、Base64、明文 URI 及 `ss`、`sssub`、`ssr`、`ssd`、`v2ray`、`trojan`；源刷新仍需联网。`raw=1` 只跳过规则，Surge、Loon、Quantumult、Quantumult X、Surfboard、Mellow 和 ClashR 等扩展目标即使无规则也走转换通道。未知目标返回错误而非 Clash。选择规则后不会因不兼容自动改成 `raw=1`。旧版 B 仅提供 v1 时，表中 v2 能力不适用，见下方 [v1 限制](#v1-api)。

## 选哪种方式

后端池不再提供 4 选 1 的手动传输方式，而是由网关按网络位置与探测结果**自动选择最优方式（私有回读 > 原生推送 v2 > v1）**：

| 自动识别结果 | 判定条件 | 数据流向与约束 |
| --- | --- | --- |
| `private_pull` 私有回读 | 托管容器、配置了内网地址，或主地址为私网 IP / 内网名称 | 强制锁定私有回读（后端回读网关临时资源），不允许手动降级为 `legacy` 或改走 `native_push`。 |
| `native_push` 原生推送 | 主地址为公网 HTTPS | 自动探测并优选 v2（匿名节点入、匿名 ID 顺序回执出，支持透明级联）> v1。**一旦探测通过即锁定原生协议，禁止降级为传统明文转发**；探测失败也不会自动明文降级。 |
| `legacy` 传统转发 | 主地址为公网明文 HTTP，或未通过原生探测且管理员显式开启「允许作为传统转换后端」的公网 HTTPS 后端 | 仅用于普通转换，不具备私有回读、原生脱敏或规则快照能力，也不会作为原生交换失败的降级路径。 |

**旧站迁移**：建议清空「安全 → 节点脱敏 → 旧版兼容回调地址」并保存，同时移除 `NODE_MASK_PUBLIC_BASE_URL` 初始值。仅当显式设置 `nodeMaskPublicBaseUrl`（后端字段 `node_mask_public_base_url`）、候选后端非空且全部为 `legacy` 时，普通 `/sub` 脱敏才可使用旧公开回调。聚合或内部规则不适用；私有回读或原生推送失败不会自动公开回调、改发真实订阅或改用 `data:` URI。

## 配置私有回读

1. 网关启动时绑定 `EXCHANGE_HOST:EXCHANGE_PORT`，默认 `127.0.0.1:27104`，Docker 容器默认 `0.0.0.0:27104`。复用已有可信网络，**不要发布此端口**。同机不同容器的回环地址互不相通。
2. 优先使用该后端的 `callbackBase`，其次是全局 `NODE_MASK_INTERNAL_BASE_URL`。两者均空时，使用具体监听地址；监听所有接口时按到所选后端的路由自动选择网关实际私有 IP 和监听端口。显式基址必须是后端可达的内网 HTTP(S) 地址，不能带账号、路径、查询或片段；直连内置监听用 HTTP。不要用展示用的 `PUBLIC_BASE_URL`。
3. 保存后点「检测能力」。私有探测用测试节点和测试规则验证回读与输出。后端内部地址优先于主地址，解析结果必须都是私网或回环地址；网关以实际连接来源 IP 校验回读。跨网络代理或 NAT 改写来源可能导致失败。

私有端口仅提供 `GET /__sg/f/{id}` 和 `HEAD`，响应 `no-store`。每个资源最多读取 6 次（含 HEAD），有效期不超过本次尝试预算且最长 120 秒，尝试结束或取消时释放。全进程暂存上限 256 项、32 MiB。来源不符、过期或超次返回 404。不要保存或复用这些地址。

## 开通原生服务与轮换凭证

1. **接收端**先准备启用且未排空的私有回读后端，或能接收 v2 的 HTTPS 网关。在「系统 → 公开服务配置 → 更多设置」保存「订阅转换接口」总开关。关闭时能力查询和提交均返回 404，凭证无法绕过；带有效规则的聚合转换也需要总开关，原始聚合另受聚合服务开关控制。
2. 在同页「原生转换服务」选择 `public`（允许匿名或有效凭证）、`credential`（提交须持凭证）或 `disabled`（关闭）。首次初始化按已存总开关设为 `public` 或 `disabled`，未设置总开关时默认 `public`。此后单独保存，重新开启总开关不会重置模式。**原生凭证不会保护传统 `/sub`**。
3. 接收端按调用方创建独立凭证，指定名称、每分钟上限和有效天数（留空不过期）。原文只返回一次，立即安全保存。**发送端**在对应 HTTPS 后端的「交换能力」填写原生推送出站凭证，保存后检测。不要复用管理密码、普通后端 Token 或订阅凭证，不要把凭证放在 URL 中。
4. 轮换时先签发新凭证，更新发送端，用受控样本完成一次实际转换，再停用并撤销旧凭证。检测能力不会用凭证试转，`lastUsedAt` 只表示通过凭证检查，不代表转换成功。停用可恢复；启用不续期，撤销不可恢复。后端主地址变更后须重新核对目标并更新或清除旧出站凭证。

匿名按规范化 IP 每 60 秒最多 30 次，认证请求按凭证独立计数（1–10000 次/分钟）。两类各共享 8 个并发名额，仍受通用 IP 限流和 IP/CIDR/UA 防护约束。即使在公开模式，显式无效、重复、已停用或过期的凭证也会被拒绝，不转匿名。

## v2 透明级联

示例：`A → B → C → 私有转换器`。A 只配置 B，B 只配置 C。先让 C 完成私有回读检测，再在 B 添加 C 的 HTTPS 主地址，在 A 添加 B 的 HTTPS 主地址。每条网关间连接均建议显式选择 `native_push`，公网 HTTPS 的 `auto` 候选也可用。B 无须安装本地转换器、填写回调地址或把 C 的地址、凭证交给 A。

- 中继须升级到声明 `cascade-v2` 的版本。旧 v2 可作为末端执行者，旧发送端不带级联字段时按已用一跳计算。v1 仍需本机私有执行端，不能作中继，也不能作为 v2 中继的降级出口。
- B 有私有执行端时优先使用，发生可重试故障且本机仍有尝试次数时可切换至原生后端。没有私有执行端时，B 汇总已就绪下游的目标、协议和各项上限，受自身上限约束。多后端的能力列表是候选并集，不代表任意组合可用；实际提交须由同一个后端完整承接。能力不含下游地址、名称或凭证。
- A 使用 B 签发的凭证；B 独立使用 C 签发的凭证，不向 C 复制入站认证、Cookie、客户端 IP 或订阅请求头。每一级执行本机的访问策略、并发和限流。**公开模式允许匿名任务使用本机配置的下游配额**，私用中继应选 `credential`，不代转时关闭原生服务。关闭本机入站原生服务不影响本机作为发起端。
- 网关间最多 4 跳（A → B 算 1 跳，私有回读不计）。每次 v2 探测通过 `X-Subgate-Cascade` 传递受限 JSON；反代请保留该头且不缓存。提交仅在协商出 `cascade-v2` 后附加 `cascade` 对象，包含 `nonce`、`via`（仅匿名标记）、`budgetMs` 和 `work`，不包含下一跳地址。每跳检查重复标记与长度，按当前剩余超时和本机路由配置取更小值，单次接收最长 30 秒。每条初始推送分支的工作预算上限为 16，中继在备选分支间拆分而不重置。探测独立计费，一次最多并行冷探测 4 个候选；有效原生结果缓存 30 秒。超深、环路、无可用路径或回执异常均不会改用普通 `/sub`。

## v2 协商与数据边界

- A 先请求 `GET /api/exchange/v2/capabilities`，**仅此端点返回 404 或 405** 才探测 v1；明确的 `service_disabled` 不再探测 v1。鉴权失败、超时、容量不足、声明无效、目标不匹配或提交失败都不是降版条件。V2 要求 `protocol=subgate`、`version=2`、`features` 含 `canonical-nodes`；还会检查 `access`、`ready`、`targets`、`maxBytes`，以及适用的 `local-rules` 和 `surge:2,3,4,5,6`。`ready` 仅表示有候选执行端；检测不等于试转或凭证验证。v2 的 `ruleSnapshot` 表示可配合规则任务，不表示接收端接受规则正文。
- A 在本地解析支持的 Clash YAML、Sing-box JSON、节点 URI 或 Base64 订阅，按目标筛选协议，在本地处理来源标签、`include` / `exclude`、`rename`、排序和名称冲突。线上只允许经校验的规范化（canonical）脱敏节点。原始订阅地址、真实节点地址与凭据、原名、来源标签、过滤表达式、规则与还原映射不发给 B。不能安全传输的扩展字段只在 A 处理；无法形成安全快照时拒绝，不放宽白名单或重发原文。B 仍能看到目标、脱敏节点数量与协议等结构信息。
- A 以 HTTPS `POST /api/exchange/v2/convert` 发送不压缩的 `application/json`，不带查询串。正文包含 `version: 2`、`requestId`（32 位十六进制）、`target`、可选 `targetVersion`（仅 Surge 的字符串版本）、`sources`（只含 `proxies` 的脱敏 YAML 字符串数组）和按特性协商的 `cascade`，不接受 v1 的 `rule`、`options` 或额外字段。凭证只放在一个 `Authorization: Bearer <凭证>` 头中。
- 末端网关用固定的 Clash 节点列表参数调用自己的私有执行端。任何一级都不接受客户端文件路径、脚本、任意下载地址或指定下一跳。核验节点身份后仅返回 `200 application/json`、`Cache-Control: no-store` 和 `{version, requestId, target, order}`。`order` 是本次匿名节点 ID 的完整排列，不是订阅。每级最多读取 512 KiB 回执；版本、请求 ID、目标不匹配，或 ID 缺失、重复、未知均拒绝。A 只用本地节点生成结果；显式 `sort` 时保留本地排序。
- v1/v2 共用总开关、凭证、IP/UA 防护、匿名和认证并发与速率额度及在途正文预算，不能靠切换版本增加额度。接收上限为 `maxSources=16`、`maxNodes=3000`、`maxSourceBytes=8 MiB`、`maxBytes=16 MiB`；提交还受协商出的 `protocols` 和更低的对端上限限制。当前声明的传输协议为 `ss`、`ssr`、`vmess`、`vless`、`trojan`、`hysteria`、`hysteria2`、`tuic`、`anytls`、`socks5`、`http`。**输入能解析、可经 B 传输、目标可表示是三项独立条件。**

### A 本地规则与输出子集

A 按请求选择本地已发布规则，或下载受保护的公网 HTTPS `config`（不接受 URL 用户信息、片段或转向其他地址）。仅解析受限 `[custom]` 数据和下述白名单依赖；策略组可使用 `[]` 引用、受限正则和 `!!GROUP=来源表达式!!名称表达式`。不执行脚本、任意模板或客户端指定的本地文件。A 在本地规范化配置上应用适用的地区分组、策略组清理、附加规则和 DNS 策略，再转换为目标格式。不能等价表达时会报错，不承诺其他客户端拥有全部 Clash 功能。

**混合规则列表**：原生 v2 在 A 本地生成 `clash`、`clashr` 或 `mihomo` 时，只跳过引用列表中的 `URL-REGEX` 条目。Clash 无法按完整 URL 匹配，不能把它扩大为域名规则。其余规则保持顺序；响应头 `X-Subgate-Skipped-Url-Regex` 给出跳过的条数，公开页预览返回 `url_regex_skipped` 警告。若过滤后任一列表为空、存在脚本、嵌套或未知指令，仍返回 `422 rule_dependency_unsupported`。内联规则、其他目标及 v1 快照不采用此兼容处理。能力探测成功并不表示实际下载的依赖内容都兼容。

下表是仓库样例和测试覆盖的**子集**，不是每个客户端、协议、参数组合的真机兼容保证。受保护路径中纯节点目标、无规则的 `singbox` 可由 A 本地完成，不要求每次都向 B 发 POST。

| 目标 | 可表示的示例及限制 |
| --- | --- |
| `clash` / `mihomo` / `clashr` | YAML 节点、策略组、分流规则与适用的动态策略；支持新旧键名，`list=true` 不携带规则。 |
| `singbox` | JSON `outbounds`、选择/测速组、路由及部分 DNS 策略；有 VLESS Reality、Hysteria2、TUIC、AnyTLS 等字段的本地序列化样例，不代表任意扩展都能跨网传输。 |
| `surge` | `ver=2` 至 `6`；示例包括 SOCKS5、3 起的 SS、4 起的 VMess，以及受版本限制的现代协议。公开页“5 / 6”沿用 `ver=5`；需要指定版本可显式传 `ver`。 |
| `loon` / `surfboard` / `quanx` | SS、部分 VMess / TLS / WebSocket、选择或测速组、域名与 IP 规则；不同客户端对时间参数、DNS、传输层字段的限制不同。 |
| `quan` / `mellow` | 旧版 Quantumult 的静态策略和部分节点列表；Mellow 的端点和基础路由，不把手动选择组替换成测速组，也不提供任意列表模式。 |
| `mixed` / `uri` / `v2ray` / `ss` / `sssub` / `ssr` / `ssd` / `trojan` | 仅节点。混合 Base64、明文 URI、VMess、SS（SIP002、SIP008 JSON、SSD）、SSR、Trojan 等按目标筛选；无可用节点或必要字段无法表示时失败。 |

`insert=true` 仅在 A 管理员显式配置 `EXCHANGE_INSERT_FILE` 后才可为相应本地/v2 普通任务插入默认节点。启动时读取一次非空普通订阅文件，最多 1 MiB；未配置、不可读、超限或聚合任务不支持插入时返回 `422 insert_unavailable`。文件内容会提供给所有能使用该功能的用户，**禁止放私人节点**。见[部署说明](DEPLOY.md)。

**跨客户端限制**：开启防 DNS 泄漏会注入 Clash Fake-IP。Surge、Loon、Surfboard、Quan/QuanX、Mellow 不能等价表达这项策略，预检会拒绝。Sing-box 不自动把 GEOIP/GEOSITE 改成第三方远程规则集。公开页请改选兼容的规则或输出格式，系统不会自动移除策略。v2 不执行脚本改写，因此不支持非空 `dev_id`。依赖按本地安全快照展开，不向客户端交付带私有回读地址的资源引用。

### 公开页预检与聚合

`GET /api/public/config` 的 `preflightEnabled: true` 表示公开页在生成长链、短链、预览或快捷导入前先向 A 同源 `POST /api/public/preflight`，JSON 与预览相同：`{"path":"/sub","query":"target=clash&url=..."}`。`query` 是原有编码的查询串，最大 16 KiB；按 IP 每 60 秒最多 30 次，须开启公开页和订阅转换。成功返回 `{ok:true, target, transport, version}`，传输可为 `local`、`private_pull`、`native_push`、`legacy` 或 `auto`，无协商版本时为 `null`。只有有效旧站配置缺少该标记才跳过；配置失败、预检失败不生成新链接。预检不抓取订阅源，不能证明依赖可下载、节点可还原或客户端可导入；实际访问会重新检查。不要在代理日志中记录请求体或完整查询串。

公开页转换必须使用分流规则。优先使用用户选定的规则，否则使用站点默认规则或第一条有效规则。无可用规则时须先输入有效规则地址。旧预设和链接反解析不再跳过规则。未选中的 UDP、XUDP、TFO、跳过证书校验开关不覆盖节点原配置。公开页禁用不支持规则的纯节点目标和 `list=true`；从旧参数恢复时须更换目标或取消仅节点模式。直接 API 与后台聚合导出不受此页面限制。`/d/<code>` 访问时沿用目标任务路径。`/agg/<token>` 保留按 UA 选择和分组默认规则；带规则可用 `?target=surge&ver=5` 等，按实际访问复核，不把聚合地址交给公开页预检。纯节点请选择 `?target=base64&raw=1` 或 `?target=uri&raw=1`，不要把 `raw=1` 当作其他格式的转换器。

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

### v1 安全规则子集

只处理可解析的 `[custom]` 基座，包括受限 `ruleset`、`custom_proxy_group`、`enable_rule_generator`、`overwrite_original_rules` 和 `clash_rule_base`。支持部分内联规则（如 `DOMAIN-SUFFIX`、`IP-CIDR`、`FINAL`）、基本选择器与指定测速地址；不接受任意正则、模板、脚本、外部提供者或任意远程 `config`。远端仅看到节点别名，名称选择器临时替换为通配项；本地还原名称后按原快照重算成员及地区标识，再执行动态后处理。

带外部依赖时，发送端只从 `https://raw.githubusercontent.com/` 或 `https://cdn.jsdelivr.net/gh/` 的合规公开仓库路径读取静态 `.list` / `.txt` 与受限 `.yaml` / `.yml` 基座，不接受查询串、片段或重定向到其他地址。最多 64 个依赖，每个列表 ≤ 2 MiB、基座 ≤ 64 KiB、合计 ≤ 6 MiB。接收端不按提交者给出的 URL 下载。安全校验同样适用于持证请求；预设、第三方后端和完整 subconverter 参数集不保证兼容。

## 管理 API

以下路径均在管理端口，使用[管理员认证](GUIDE.md)，不能用原生转换凭证替代。时间戳为 Unix 毫秒。

| 方法与路径 | 请求或响应 |
| --- | --- |
| `GET /api/admin/exchange` | `{mode, credentials, runtime}`；凭证列表仅含 `id`、`name`、`enabled`、`expiresAt`、`rpm`、`lastUsedAt`、`createdAt`。`runtime` 为只读运行态摘要（`protocolVersion` 当前部署协议版本、私有执行端数量、v2 级联就绪/候选数、v1/v2 就绪状态、内网私有回读监听地址、默认插入文件加载状态、跳数/体积/节点/速率/并发上限与支持的目标/协议/特性列表），不含后端地址或凭证。 |
| `PUT /api/admin/exchange` | 例如 `{"mode":"credential"}`，只更新原生模式。 |
| `POST /api/admin/exchange/credentials` | `{name, rpm, expiresAt}`；名称去空白后 1–64 字符，无控制字符；过期时间须在未来，省略或 `null` 表示永不过期。只在创建时返回 `{token}`。 |
| `PUT /api/admin/exchange/credentials/{id}` / `DELETE /api/admin/exchange/credentials/{id}` | PUT 传 `{"enabled":false}` 或 `{"enabled":true}` 切换状态；DELETE 永久撤销。 |
| `GET /api/admin/exchange/backends` | `items` 含 `id`、`mode`（`auto` / `legacy`）、`autoTransport`（`private_pull` / `native_push` / `legacy`）、`allowLegacy`、`canAllowLegacy`、`callbackBase`、`hasCredential`、`transport`、`mask`、`ruleSnapshot`、`reason`、`checkedAt`，以及协商的 `version`、`targets`、`features`、`protocols`、`maxBytes`。无版本或大小时为 `null`，未声明列表为空。原生探测结果和可重试失败缓存约 30 秒，其他检测结果通常缓存 5 分钟；`unknown` 表示尚无有效结果。 |
| `PUT /api/admin/exchange/backends/{id}` | `{allowLegacy, callbackBase, credential}`（兼容可选 `mode`: `auto` / `legacy`，拒绝 `private_pull` / `native_push` 手动覆盖）。仅托管/内网后端可设置 `callbackBase`；仅可兼容的公网 HTTPS 后端可设置 `allowLegacy: true`；已验证的原生后端、自身回环、级联环路、超深、已关闭或未就绪的原生服务均禁止此项（与非空 `credential` 互斥）；省略 `credential` 保留，空字符串清除，非空须为最多 512 个不含空格的可见 ASCII 字符。 |
| `POST /api/admin/exchange/backends/{id}/probe` | 强制检测。`{"ok":true}` 仅表示检测完成，重新读取后端列表查看能力与原因。 |

## 后端池诊断

常规连接成功只代表后端在线。若网关将自己的公网域名当作后端，浏览器直接查看能力仍可能得到 `ready: true`；网关探测携带 `X-Subgate-Cascade`，同一进程会认出自己的本次标记并阻止回环。请保留该请求头、响应状态及 JSON 正文，不缓存能力响应。不要仅按域名相同或版本相同判断自指。

后端列表的 `transport` 表示实际选择的传输方式，探测失败不会把 `native_push` 标成 `legacy`。检查 `reason` 和 `checkedAt` 判断是否就绪；修正地址后重新「检测能力」。若所有路径均不可用，v2 能力响应在 `ready: false` 时可带可选 `reason`（`cascade_loop` 或 `cascade_depth_exceeded`）。上游只接受已知原因，不透传下游地址和错误正文。旧接收端对首次单标记探测返回的 422 `cascade_limit` 兼容为自身回环；经中继报告时只标记级联循环。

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
| 400 `invalid_payload` / `invalid_filter`、413 `payload_too_large` | 检查内容类型、规范快照、筛选或重命名表达式、字段与大小；减少源、节点或依赖。 |
| 401 `credential_required` / 403 `access_denied` | 检查唯一 Bearer 头、有效期、启用状态和 IP / UA 防护。 |
| 404 `service_disabled` | 检查已保存的总开关及原生模式。 |
| 422 `backend_self_reference` | 后端地址指回当前实例。移除该条目或改用另一台独立网关，不能通过明文兼容绕过。 |
| 422 / 503 `cascade_loop` | 上下游存在重复实例；逐级检查回指的地址或反代。 |
| 422 / 503 `cascade_depth_exceeded` | 原生级联超过 4 跳；缩短链路或改用更近的私有执行端。 |
| 503 `backend_no_executor` | 远端返回了原生声明但未就绪，检查其私有转换器或下游。 |
| 422 `native_protocol_missing` | v2、v1 能力路径均不存在或方法不支持，检查协议版本与反代路径。 |
| 422 `backend_capability_invalid` | 收到重定向、网页或无效能力声明，检查基址、反代路由和响应格式。 |
| 422 `target_unsupported` / `backend_capability_missing` / `rule_snapshot_unsupported` / `rule_dependency_unsupported` | 检查目标、后端能力、规则与依赖；精简为安全子集或使用兼容的可信私有后端。 |
| 422 `unsupported_options` / `rule_not_representable` / `node_not_representable` | 移除不兼容选项，检查是否把规则用于纯节点目标，或选择能完整表达节点、策略和 DNS 的格式。 |
| 422 `insert_unavailable` | 关闭插入选项，或由 A 管理员检查默认节点文件并重启；不能通过请求指定文件。 |
| 429 `rate_limited` / 503 `capacity_exhausted` | 降低请求频率或并发；仅在 `retryable` 为真时退避，优先遵循 `Retry-After`。 |
| 503 `callback_unreachable` / `backend_unavailable` / 504 `backend_timeout` | 检查实际私网路由、回读来源、后端就绪与超时预算，再检测能力。 |
| 503 `backend_auth_required` | 核对远端签发的出站凭证和 HTTPS 目标；不要只按 503 自动重试。 |
| 502 `conversion_result_invalid` / `mask_restore_failed` / `rule_postprocess_failed` | 输出、还原或规则后处理未通过核验。用最小测试样本检查转换器是否改写节点、组或规则，不要切换到明文重发。 |

## English

**Backend diagnostics.** A direct browser check can succeed even if a gateway points back to itself. Preserve the `X-Subgate-Cascade` header and JSON error status at the reverse proxy. A failed native probe is not a legacy converter. Remove a self-reference or use another instance. A v2 `ready: false` response can include `reason` for a cascade loop or a hop-limit failure. No downstream addresses or free-form messages are forwarded.

**Network capability summary.** A client may reach its local Subgate A over LAN or VPN. A renders unruled Clash/Mihomo, Sing-box, Base64, URI and single-protocol subscriptions locally. Extended clients still need conversion even with `raw=1` (skip rules). An auto HTTPS candidate never grants permission to forward source URLs on failed discovery; explicitly select `legacy` for traditional HTTPS converters. For masking and local rules, A can use a trusted private converter or submit supported snapshots to an HTTPS Subgate B. B can execute locally or relay to a configured HTTPS Subgate C. Only A restores and postprocesses. A plain Internet-facing Subconverter cannot pull snapshots from an unreachable A. If clients use B directly, B handles their original URLs and its own private converter follows the private-pull model. Only reverse proxy B's user listener; never publish all exposed ports with `-P`.

**A single public backend.** Give local A one HTTPS backend pointing at B, explicitly choose `native_push`, enable node masking and clear the old callback. Only the terminal gateway needs an enabled private executor. Each relay must support `cascade-v2`. Check the negotiated version, targets and features in the backend pool. Native candidates require protected routing; traditional HTTPS converters must be configured as `legacy`. Only a 404/405 from `GET /api/exchange/v2/capabilities` triggers v1 discovery; authentication, network, schema or execution errors do not authorize a downgrade.

**V2 wire contract.** A filters, renames and labels nodes locally. `POST /api/exchange/v2/convert` sends uncompressed JSON containing only `version: 2`, a per-request `requestId`, `target`, optional Surge `targetVersion` and canonical masked YAML `sources`, plus `cascade` only when negotiated. No source URLs, original names, real node credentials, filters, rule files or local mappings go to B. Unsafe extra fields stay local or the job is rejected. Each hop checks the result and returns only `{version, requestId, target, order}`; A requires an exact permutation of anonymous IDs and renders from its own data. Both versions share authentication, rate, concurrency and body limits. No scripts, caller-selected files or caller-selected destinations.

**Outputs and checks.** The public converter requires a routing rule. It uses the selected rule, the site default or the first valid rule. If none is available, enter a valid rule URL. Old presets and parsed links cannot bypass this requirement. Node-only targets and list mode remain available outside the public converter through the API. Script rewriting (`dev_id`), incompatible Clash Fake-IP policies and unsupported GEOIP/GEOSITE translations are rejected, never silently stripped. A applies supported policies locally before rendering Clash/Mihomo/ClashR, Sing-box, Surge 2–6, Loon, Surfboard, Quan/QuanX or Mellow subsets. Node-only formats and unruled Sing-box can run locally. Unsupported nodes, rules or options may fail; this is not full client parity. `POST /api/public/preflight` checks `/sub` capability before link generation, preview or quick import, not source availability. Aggregates recheck on access: e.g. `?target=surge&ver=5` with rules or `?target=uri&raw=1` without. Optional `EXCHANGE_INSERT_FILE` is read by A once at startup (nonempty regular subscription file, at most 1 MiB). All users of insertion can receive its nodes; never use private nodes. If unavailable, local/v2 `insert=true` returns 422 `insert_unavailable`.

- **Private pull** uses a trusted local converter. Reuse the existing LAN or Docker network. `EXCHANGE_HOST` defaults to `127.0.0.1` outside Docker and `0.0.0.0` in Docker; `EXCHANGE_PORT` defaults to `27104`. Never publish or publicly proxy this port. The backend's `callbackBase` takes precedence over `NODE_MASK_INTERNAL_BASE_URL`; otherwise the gateway uses its bound address or the actual private source IP on the route to that backend. Do not use the display URL or another container's loopback address. Temporary reads are bound to the backend peer IP, so check NAT and routing on `callback_unreachable`.
- **Native push** sends masked snapshots over HTTPS to one compatible Subgate receiver. V1 remains terminal. V2 prefers private execution and can relay over configured HTTPS v2 links (four hops maximum). Preserve `X-Subgate-Cascade` on discovery. The negotiated JSON `cascade` object carries opaque per-trace markers, remaining milliseconds and a split work budget, not addresses. Each hop uses its own credential and quotas; anonymous users on a public relay also consume its downstream allowance. Use credential mode to restrict transit. The origin verifies output and restores real values locally. No automatic public callback, unmasked retry or `data:` URI fallback is provided.
- **Migration:** clear the saved legacy callback URL and remove `NODE_MASK_PUBLIC_BASE_URL`. Only ordinary masked requests without an aggregate or internal rule can use an explicitly configured old callback, and only when every eligible backend is explicitly set to `legacy`.

**Access and credentials.** The saved conversion API master switch controls both v1 and v2 endpoints. At first initialization an enabled or unset switch seeds `public`; a closed switch seeds `disabled`. Reopening the switch does not reset this choice. In **Native conversion service**, choose `public`, `credential` or `disabled`. This does not protect legacy `/sub`. In credential mode, issue a separate credential on the receiver, copy it once and save it as the outbound credential for the sender's HTTPS backend. Do not reuse an admin or legacy backend token. Test a conversion before revoking the old credential: discovery does not authenticate a conversion. Recheck credentials after a backend URL change. Back up SQLite, `db.key` and any configured `SUBGATE_SECRET_KEY`; `exchange_credentials` stores only inbound digests and metadata, while `settings` holds `exchangeMode` and `exchangeBackendSettings` with encrypted outbound credentials.

**Admin API.** Use admin authentication on the admin port. `GET` / `PUT /api/admin/exchange` lists settings (including read-only `runtime` summary with readiness counts, private listener address, insert-file status, protocol/target/feature lists and shared limits — no backend addresses or credentials) or changes the mode. `POST /api/admin/exchange/credentials` issues a credential; `PUT` or `DELETE` on `.../credentials/{id}` toggles or revokes it. List backend capabilities with `GET /api/admin/exchange/backends`, update `.../backends/{id}` with `PUT`, then `POST` to `.../backends/{id}/probe` and read the list again for results. Omit `credential` to retain it; send an empty string to clear it.

**V1 API and shared limits.** `GET /api/exchange/v1/capabilities` reports readiness and supported targets without credentials when enabled. `POST /api/exchange/v1/convert` takes uncompressed JSON with `version: 1`, `target`, canonical masked `sources`, string-valued `options` and an optional safe `rule` snapshot. Use one `Authorization: Bearer <credential>` header when required. Invalid credentials never fall back to anonymous access. Anonymous requests are limited to 30/min per IP; each credential has its own 1–10000/min limit. Each lane shares eight concurrent slots. General IP and user-agent controls still apply.

The in-flight request body budget is 32 MiB. Name filters are reapplied locally after restoring aliases. V1 supports only verifiable Clash, Mihomo and ClashR snapshots: up to 16 sources, 3000 nodes, 8 MiB of source data and a 16 MiB request. Do not send real subscriptions, arbitrary URLs, scripts or raw INI. The sender resolves allowlisted public rule dependencies; credentials do not relax validation. Not all parameters, rules or third-party converters are compatible. A successful response is masked plain text, not a ready-to-use subscription. For failures, retain `requestId` and `reason`, never credentials or temporary URLs. Retry only when `retryable` is true, respecting `Retry-After` when present.
