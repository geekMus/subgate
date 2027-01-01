# 原生转换、私有回读与凭证迁移

[English](#english) · [部署边界](DEPLOY.md) · [配置与备份](GUIDE.md)

## 内网与公网能力报告

先区分**客户端访问 A**与**A 向 B 提交任务**。本地 Subgate A 可以没有公网入站；客户端仍须通过局域网或 VPN 访问 A 的公开页、订阅或短链。要让 A 只配置一个公网后端，按以下顺序操作：

1. 在公网 Subgate B 开启订阅转换与原生转换服务，配置可信私有执行器或另一台 HTTPS Subgate C。只有末端网关需要私有执行器。只在 HTTPS 入口反代 B 的用户端口 `27100`，不公开管理口 `27101`、私有回读口 `27104` 或转换器端口。
2. 在 A「转换 → 后端池」只添加 B 的 HTTPS 主地址，按需填写 B 签发的独立出站凭证。在「交换能力」检测并确认 `native_push`、目标与特性。A 只需出站访问订阅源、规则依赖和 B，无需本地转换器或公网回调。
3. 客户端使用 A 的 `/sub`、公开页、`/d/<code>` 或 `/agg/<token>`。**若客户端直接使用 B，原始链接由 B 处理**，不再由 A 保护。

私有回读与公网原生转换共用同一套受保护的转换引擎。A 抓取真实内容、筛选和重命名节点、编译规则，按真实名称和来源组装策略，执行动态后处理并渲染。需要执行器时，A 只交付规范化匿名节点，核验返回的匿名 ID 顺序后才使用本地数据生成结果。

| 请求 | A → 可信私有执行器 | A → 公网 Subgate B | A → 普通公网第三方转换器 |
| --- | --- | --- | --- |
| 受保护的 `/sub`、公开页转换与对应短链 | 执行器从 A 的私有监听回读临时匿名节点，A 核验输出 | A 通过 HTTPS 提交匿名节点；B 在末端执行或中继，不回连 A | 不支持，不作为失败后的降级路径 |
| 带规则聚合、已发布动态规则、受支持的远程 `config` | 规则只在 A 处理，不交给执行器 | 规则只在 A 处理，不交给 B | 不承接受保护的规则任务 |
| 无规则聚合的本地直出格式 | A 本地直出 | A 本地直出 | A 本地直出 |
| 普通、不要求保护的直接请求 | 可按普通路径转发 | 原生转换不会传递源 URL | 可独立使用传统转发，第三方可能看到原始 URL |

无规则聚合可本地直出 Clash/Mihomo YAML、Sing-box JSON、Base64、明文 URI 及 `ss`、`sssub`、`ssr`、`ssd`、`v2ray`、`trojan`；源刷新仍需联网。`raw=1` 只跳过规则，Surge、Loon、Quantumult、Quantumult X、Surfboard、Mellow 和 ClashR 等扩展目标即使无规则也走转换通道。未知目标返回错误而非 Clash。选择规则后不会因不兼容自动改成 `raw=1`。

## 选哪种方式

节点脱敏默认开启，普通 `/sub` 也使用受保护的转换通道。后台已保存的选择优先于启动环境变量 `NODE_MASK_ENABLED`，升级不覆盖显式关闭。若只使用普通第三方转换器，必须先明确接受它可能看到原始订阅地址，再关闭节点脱敏。关闭此开关不会取消原生转换的匿名校验。

后端池按网络位置与探测结果自动识别传输方式。受保护任务只使用本地处理、私有回读或原生转换；传统第三方转换器是独立功能。

| 自动识别结果 | 判定条件 | 数据流向与约束 |
| --- | --- | --- |
| `private_pull` 私有回读 | 托管容器、配置了内网地址，或主地址为私网 IP / 内网名称 | 受保护任务中，私有执行器只回读网关的临时匿名节点；不能手动改为其他传输。 |
| `native_push` 原生转换 | 主地址为公网 HTTPS | 自动探测，提交匿名节点并核验 ID 顺序回执。已识别的原生转换服务不能改为传统转发。 |
| `legacy` 传统转发 | 主地址为公网明文 HTTP，或未通过原生探测且管理员显式开启「允许作为传统转换后端」的公网 HTTPS 后端 | 仅用于普通转换，可能向第三方提供源 URL，不承接受保护的任务，也不是原生转换失败的降级路径。 |

`/convert`、`/render`、`/getprofile` 等第三方转换器专用路径不属于原生订阅接口，不会将请求直接转发到原生后端。只配置公网 Subgate 时使用 `/sub`、聚合、短链或公开页。

探测、鉴权、执行或回执验证失败都不允许把受保护的请求改为明文转发、公开回调或 `data:` URI。即使管理员允许普通请求使用传统第三方转换器，也不改变这条边界。

## 配置私有回读

1. 网关启动时绑定 `EXCHANGE_HOST:EXCHANGE_PORT`，默认 `127.0.0.1:27104`，Docker 容器默认 `0.0.0.0:27104`。复用已有可信网络，**不要发布此端口**。同机不同容器的回环地址互不相通。
2. 优先使用该后端的 `callbackBase`，其次是全局 `NODE_MASK_INTERNAL_BASE_URL`。两者均空时，使用具体监听地址；监听所有接口时按到所选后端的路由自动选择网关实际私有 IP 和监听端口。显式基址必须是后端可达的内网 HTTP(S) 地址，不能带账号、路径、查询或片段；直连内置监听用 HTTP。不要用展示用的 `PUBLIC_BASE_URL`。
3. 保存后点「检测能力」。私有探测用合成样本验证回读与输出。后端内部地址优先于主地址，解析结果必须都是私网或回环地址；网关以实际连接来源 IP 校验回读。跨网络代理或 NAT 改写来源可能导致失败。

私有端口仅提供 `GET /__sg/f/{id}` 和 `HEAD`，响应 `no-store`。每个资源最多读取 6 次（含 HEAD），有效期不超过本次尝试预算且最长 120 秒，尝试结束或取消时释放。全进程暂存上限 256 项、32 MiB。来源不符、过期或超次返回 404。不要保存或复用这些地址。

## 开通原生转换服务与轮换凭证

1. **接收端**先准备启用且未排空的私有回读后端，或支持原生转换的 HTTPS 网关。在「系统 → 公开服务配置 → 更多设置」保存「订阅转换接口」总开关。关闭时能力查询和提交均返回 404，凭证无法绕过；带有效规则的聚合转换也需要总开关，原始聚合另受聚合服务开关控制。
2. 在同页「原生转换服务」选择 `public`（允许匿名或有效凭证）、`credential`（提交须持凭证）或 `disabled`（关闭）。首次初始化按已存总开关设为 `public` 或 `disabled`，未设置总开关时默认 `public`。此后单独保存，重新开启总开关不会重置模式。**原生凭证不会保护传统 `/sub`**。
3. 接收端按调用方创建独立凭证，指定名称、每分钟上限和有效天数（留空不过期）。原文只返回一次，立即安全保存。**发送端**在对应 HTTPS 后端的「交换能力」填写原生转换出站凭证，保存后检测。不要复用管理密码、普通后端 Token 或订阅凭证，不要把凭证放在 URL 中。
4. 轮换时先签发新凭证，更新发送端，用受控样本完成一次实际转换，再停用并撤销旧凭证。检测能力不会用凭证试转，`lastUsedAt` 只表示通过凭证检查，不代表转换成功。停用可恢复；启用不续期，撤销不可恢复。后端主地址变更后须重新核对目标并更新或清除旧出站凭证。

匿名按规范化 IP 每 60 秒最多 30 次，认证请求按凭证独立计数（1–10000 次/分钟）。两类各共享 8 个并发名额，仍受通用 IP 限流和 IP/CIDR/UA 防护约束。即使在公开模式，显式无效、重复、已停用或过期的凭证也会被拒绝，不转匿名。

## 原生转换级联

示例：`A → B → C → 私有转换器`。A 只配置 B，B 只配置 C。先让 C 完成私有回读检测，再在 B 添加 C 的 HTTPS 主地址，在 A 添加 B 的 HTTPS 主地址。网关间使用自动识别的 `native_push`。B 无须安装本地转换器、填写回调地址或把 C 的地址、凭证交给 A。

- 中继须声明 `cascade-v2`。每一跳只处理匿名节点，验证下游回执，不传递真实订阅、规则或还原映射。
- B 有私有执行器时优先使用，发生可重试故障且本机仍有尝试次数时可切换至原生后端。没有私有执行器时，B 汇总已就绪下游的目标、协议和各项上限，受自身上限约束。多后端的能力列表是候选并集，不代表任意组合可用；实际提交须由同一个后端完整承接。能力不含下游地址、名称或凭证。
- A 使用 B 签发的凭证；B 独立使用 C 签发的凭证，不向 C 复制入站认证、Cookie、客户端 IP 或订阅请求头。每一级执行本机的访问策略、并发和限流。**公开模式允许匿名任务使用本机配置的下游配额**，私用中继应选 `credential`，不代转时关闭原生转换服务。关闭本机入站原生转换服务不影响本机作为发起端。
- 网关间最多 4 跳（A → B 算 1 跳，私有回读不计）。每次原生转换探测通过 `X-Subgate-Cascade` 传递受限 JSON；反代请保留该头且不缓存。原生后端必须声明 `cascade-v2`，提交必须附加 `cascade` 对象，包含 `nonce`、`via`（仅匿名标记）、`budgetMs` 和 `work`，不包含下一跳地址。每跳检查重复标记与长度，按当前剩余超时和本机路由配置取更小值，单次接收最长 30 秒。每条初始推送分支的工作预算上限为 16，中继在备选分支间拆分而不重置。探测独立计费，一次最多并行冷探测 4 个候选；有效原生结果缓存 30 秒。超深、环路、无可用路径或回执异常均不会改用普通 `/sub`。

## 原生转换接口与数据边界

- A 通过 `GET /api/exchange/v2/capabilities` 检测能力，服务开启时无需凭证。线协议固定为 `protocol=subgate`、`version: 2`，`features` 必须包含 `canonical-nodes`；还会检查 `access`、`ready`、`targets`、`maxBytes`，以及适用的 `local-rules` 和 `surge:2,3,4,5,6`。`ready` 仅表示有候选执行路径；检测不等于试转或凭证验证。`ruleSnapshot` 表示可配合规则任务，不表示接收端接受规则正文。
- A 在本地解析支持的 Clash YAML、Sing-box JSON、节点 URI 或 Base64 订阅，按目标筛选协议，在本地处理来源标签、`include` / `exclude`、`rename`、排序和名称冲突。线上只允许经校验的规范化（canonical）脱敏节点。原始订阅地址、真实节点地址与凭据、原名、来源标签、过滤表达式、规则与还原映射不发给私有执行器或 B。不能安全传输的扩展字段只在 A 处理；无法形成安全快照时拒绝，不放宽白名单或重发原文。B 仍能看到目标、脱敏节点数量与协议等结构信息。
- A 以 HTTPS `POST /api/exchange/v2/convert` 发送不压缩的 `application/json`，不带查询串。正文包含 `version: 2`、`requestId`（32 位十六进制）、`target`、可选 `targetVersion`（仅 Surge 的字符串版本）、`sources`（只含 `proxies` 的脱敏 YAML 字符串数组）和必填的 `cascade`，不接受 `rule`、`options` 或额外字段。凭证只放在一个 `Authorization: Bearer <凭证>` 头中。
- 末端网关用固定的 Clash 节点列表参数调用自己的私有执行器。任何一级都不接受客户端文件路径、脚本、任意下载地址或指定下一跳。核验节点身份后仅返回 `200 application/json`、`Cache-Control: no-store` 和 `{version, requestId, target, order}`。`order` 是本次匿名节点 ID 的完整排列，不是订阅。每级最多读取 512 KiB 回执；版本、请求 ID、目标不匹配，或 ID 缺失、重复、未知均拒绝。A 只用本地节点生成结果；显式 `sort` 时保留本地排序。
- 在途正文总预算 32 MiB；未声明长度按 16 MiB 预留，读取预算 10 秒。接收上限为 `maxSources=16`、`maxNodes=3000`、`maxSourceBytes=8 MiB`、`maxBytes=16 MiB`；提交还受协商出的 `protocols` 和更低的对端上限限制。当前声明的传输协议为 `ss`、`ssr`、`vmess`、`vless`、`trojan`、`hysteria`、`hysteria2`、`tuic`、`anytls`、`socks5`、`http`。**输入能解析、可经 B 传输、目标可表示是三项独立条件。**

聚合分组订阅和普通受保护订阅共用匿名节点校验。A 提交匿名节点标识和解析协议所需的最少字段。匿名 VMess 节点统一使用 `cipher: auto` 和 `alterId: 0`。原始加密方式、字符串形式的 `alterId` 和空的 `servername` 等客户端选项保存在 A 的本地快照中，A 核验回执后按目标格式输出。

### A 本地规则与输出子集

A 按请求选择本地已发布规则，或下载受保护的公网 HTTPS `config`（不接受 URL 用户信息、片段或转向其他地址）。仅解析受限 `[custom]` 数据和下述白名单依赖；策略组可使用 `[]` 引用、受限正则和 `!!GROUP=来源表达式!!名称表达式`。不执行脚本、任意模板或客户端指定的本地文件。A 在本地规范化配置上应用适用的地区分组、策略组清理、附加规则和 DNS 策略，再转换为目标格式。不能等价表达时会报错，不承诺其他客户端拥有全部 Clash 功能。

带外部依赖时，A 只从 `https://raw.githubusercontent.com/` 或 `https://cdn.jsdelivr.net/gh/` 的合规公开仓库路径读取静态 `.list` / `.txt` 与受限 `.yaml` / `.yml` 基座，不接受查询串、片段或重定向到其他地址。最多 64 个依赖，每个列表 ≤ 2 MiB、基座 ≤ 64 KiB、合计 ≤ 6 MiB。持证请求也不能放宽校验；不保证支持所有预设或完整的 subconverter 参数集。

**混合规则列表**：受保护的转换在 A 本地生成 `clash`、`clashr` 或 `mihomo` 时，只跳过引用列表中的 `URL-REGEX` 条目。Clash 无法按完整 URL 匹配，不能把它扩大为域名规则。其余规则保持顺序；响应头 `X-Subgate-Skipped-Url-Regex` 给出跳过的条数，公开页预览返回 `url_regex_skipped` 警告。若过滤后任一列表为空、存在脚本、嵌套或未知指令，仍返回 `422 rule_dependency_unsupported`。内联规则与其他目标不采用此兼容处理。能力探测成功并不表示实际下载的依赖内容都兼容。

下表是仓库样例和测试覆盖的**子集**，不是每个客户端、协议、参数组合的真机兼容保证。受保护路径中纯节点目标、无规则的 `singbox` 可由 A 本地完成，不要求每次都向 B 发 POST。

| 目标 | 可表示的示例及限制 |
| --- | --- |
| `clash` / `mihomo` / `clashr` | YAML 节点、策略组、分流规则与适用的动态策略；支持新旧键名，`list=true` 不携带规则。 |
| `singbox` | JSON `outbounds`、选择/测速组、路由及部分 DNS 策略；有 VLESS Reality、Hysteria2、TUIC、AnyTLS 等字段的本地序列化样例，不代表任意扩展都能跨网传输。 |
| `surge` | `ver=2` 至 `6`；示例包括 SOCKS5、3 起的 SS、4 起的 VMess，以及受版本限制的现代协议。公开页“5 / 6”沿用 `ver=5`；需要指定版本可显式传 `ver`。 |
| `loon` / `surfboard` / `quanx` | SS、部分 VMess / TLS / WebSocket、选择或测速组、域名与 IP 规则；不同客户端对时间参数、DNS、传输层字段的限制不同。 |
| `quan` / `mellow` | 旧版 Quantumult 的静态策略和部分节点列表；Mellow 的端点和基础路由，不把手动选择组替换成测速组，也不提供任意列表模式。 |
| `mixed` / `uri` / `v2ray` / `ss` / `sssub` / `ssr` / `ssd` / `trojan` | 仅节点。混合 Base64、明文 URI、VMess、SS（SIP002、SIP008 JSON、SSD）、SSR、Trojan 等按目标筛选；无可用节点或必要字段无法表示时失败。 |

`insert=true` 仅在 A 管理员显式配置 `EXCHANGE_INSERT_FILE` 后才可为受支持的本地或受保护的普通任务插入默认节点。启动时读取一次非空普通订阅文件，最多 1 MiB；未配置、不可读、超限或聚合任务不支持插入时返回 `422 insert_unavailable`。文件内容会提供给所有能使用该功能的用户，**禁止放私人节点**。见[部署说明](DEPLOY.md)。

**跨客户端限制**：开启防 DNS 泄漏会注入 Clash Fake-IP。Surge、Loon、Surfboard、Quan/QuanX、Mellow 不能等价表达这项策略，预检会拒绝。Sing-box 不自动把 GEOIP/GEOSITE 改成第三方远程规则集。公开页请改选兼容的规则或输出格式，系统不会自动移除策略。原生转换不执行脚本改写，因此不支持非空 `dev_id`。依赖按本地安全快照展开，不向客户端交付带私有回读地址的资源引用。

### OpenClash 和 Mihomo 的代理提供者与规则提供者

生成内联代理集合时，网关会从 `proxies` 与 `payload` 同步省略节点顶层值为 `null` 的可选字段，例如 `flow: null`。Mihomo 会拒绝此类空值并报告 `filed payload[索引][字段] invalid`。有效的 `flow`、空字符串、`false` 和数字 `0` 会原样保留。

输出混合订阅、节点链接或 Sing-box 出站时，`flow`、`servername` 和 `sni` 的 `null` 或空字符串按未填写处理。显式填写的服务器名称和必填字段仍按目标格式校验。

原生转换、受保护的私有转换以及无规则聚合直出，在 `target=mihomo` 或 Clash 输出识别到 OpenClash、Mihomo、Clash.Meta、Clash Verge、FlClash、Clash Party、Clash Nyanpasu、ClashX Meta、Sparkle 客户端时，在本地最终 YAML 中生成一份 `type: inline` 的 `proxy-providers`。只镜像筛选、重命名和策略处理后的 `proxies`，不改写策略组成员，不把上游提供者的地址、请求头或内部来源标签复制给客户端。名称与公开节点或组重名时追加下划线。匿名交换快照不含提供者。

在上述客户端且未显式开启 `expand=true`、`list=true`、`new_name=false` 时（聚合直链可传 `?expand=true` 覆盖），本地规则编译器会将白名单远程规则集生成为 `type: http`、`behavior: classical`、`format: text` 的 `rule-providers` 与 `RULE-SET,<名称>,<策略组>`，避免将所有远程规则平铺为上万条内联规则；引用自建规则集（`ruleset:<id>`）时，若开启公开且已配置 `PUBLIC_BASE_URL`，则输出 `type: http`（指向 `/rulesets/<id>.list`），否则输出离线 `type: inline` 提供者。若同时开启防 DNS 泄露，后处理会自动为非 `domain` 行为的 `RULE-SET` 补齐 `,no-resolve`，并在 `GEOIP,CN` 前自动注入 MetaCubeX `geosite-cn`（`behavior: domain`、`format: mrs`）以补齐现代国内域名直连覆盖。

ClashR、旧键名、仅节点输出以及未识别为支持现代特性的经典 Clash 不添加 `proxy-providers` 或 `rule-providers`。若附加 `proxy-providers` 会使 YAML 超出 16 MiB，则只返回原配置。代理集合随订阅更新，不是额外的 HTTP 订阅；`subscription-userinfo` 仍按原有来源及聚合隐藏设置返回。不会代拉来源配置内的嵌套提供者。

### 公开页预检与聚合

公开页在生成长链、短链、预览或快捷导入前先向 A 同源 `POST /api/public/preflight`，JSON 与预览相同：`{"path":"/sub","query":"target=clash&url=..."}`。`query` 是原有编码的查询串，最大 16 KiB；按 IP 每 60 秒最多 30 次，须开启公开页和订阅转换。成功返回 `{ok:true, target, transport}`，传输可为 `local`、`private_pull`、`native_push`、`legacy` 或 `auto`。配置或预检失败时不生成新链接，缺少配置字段也不能绕过预检。预检不抓取订阅源，不能证明依赖可下载、节点可还原或客户端可导入；实际访问会重新检查。不要在代理日志中记录请求体或完整查询串。

公开页根据生成类型和「仅输出节点信息」决定是否使用分流规则，预设和反解析链接也遵循以下约定：

- **完整配置**：Clash、Mihomo、ClashR、Sing-box、Surge 2–6、Loon、Surfboard、Quan、QuanX 和 Mellow 使用选定的规则，否则使用站点默认规则或第一条有效规则。没有可用规则时须输入有效规则地址。具体节点、规则和 DNS 策略仍须能由目标格式表达。
- **仅节点**：`mixed`、`uri`、`v2ray`、`ss`、`sssub`、`ssr`、`ssd`、`trojan` 不发送 `config` 或 `expand`。`mixed` 默认输出混合 Base64，`uri` 输出明文链接，`v2ray` 仅输出 VMess。切回完整配置可恢复先前的规则选择。
- **列表模式**：开启 `list=true` 也不应用规则，不附带完整配置专用的 DNS 选项。Mellow 不支持此模式。直接 API 显式给纯节点或列表模式传入规则仍可能被拒绝。
- **自动判断**：完整配置模式保留规则供能使用规则的客户端下载。实际识别为 Shadowrocket 或 V2Ray 时跳过规则，浏览器预览默认按 Clash 处理。

未选中的 UDP、XUDP、TFO、跳过证书校验开关不覆盖节点原配置。`/d/<code>` 访问时沿用目标任务路径。`/agg/<token>` 保留按 UA 选择和分组默认规则；带规则可用 `?target=surge&ver=5` 等，按实际访问复核，直接订阅时不经过公开页预检。纯节点请选择 `?target=base64&raw=1` 或 `?target=uri&raw=1`，不要把 `raw=1` 当作其他格式的转换器。

**把聚合链接填入公开页的订阅来源**与直接订阅不同。公开页仍预检 `/sub`，来源可带 `tag:标签,` 或与其他链接混用。转换入口读取分组已过滤、去重、排序和重命名的节点，不重复套用分组默认规则或来源链接中的 `config`，仅在生成完整配置时应用本次转换选择的规则。即使关闭全局节点脱敏，这类任务仍走受保护的转换，不向执行器发送聚合链接，也不回退到明文转换或旧的转换结果。

- **在 A 填 A**：使用当前公开入口、设置中的公开地址或本机用户监听地址的 `/agg/<token>`，也支持直达该分组的本站 `/d/<code>`。在 A 本地读取快照，不发 HTTP，不刷新上游。预检、预览及失败的转换不扣本站分组次数；成功下载前在同一事务中对每个分组、每个来源短码各计一次。分组停用、短链过期或禁止浏览器访问时不返回节点，额度耗尽返回 410。预检不代表浏览器一定可预览，禁止浏览器的分组仍可供订阅客户端使用。流量和到期时间沿用分组的隐藏设置。
- **在 B 填 A**：使用 A 的 `/agg/<token>` 直链，并在 B 选择规则。B 以 `?target=clash&raw=1` 读取 A 的节点，A 仍检查浏览器限制与访问上限。预检不请求 A；预览、下载等实际读取由 A 计次，即使之后 B 的转换失败也不会撤销。B 不扣本地同名分组的次数。**仅将链接交给可信的 B**：作为转换入口的 B 能看到链接和节点，和 A 将匿名任务发给执行器 B 不同。
- **使用内网地址**：本站聚合走本地快照，无需开启内网访问。其他实例（包括同机不同端口的服务）与普通订阅一样受转换入口的出站策略限制，默认禁止访问回环和私网地址。

## 管理 API

以下路径均在管理端口，使用[管理员认证](GUIDE.md)，不能用原生转换凭证替代。时间戳为 Unix 毫秒。

| 方法与路径 | 请求或响应 |
| --- | --- |
| `GET /api/admin/exchange` | `{mode, credentials, runtime}`；凭证列表仅含 `id`、`name`、`enabled`、`expiresAt`、`rpm`、`lastUsedAt`、`createdAt`。`runtime` 为只读运行态摘要（`privateExecutors` 私有执行器数、`relaysReady` 已就绪中继数、`relayCandidates` 中继候选数、`ready` 是否有私有执行器或已就绪中继、内网私有回读监听地址、默认插入文件加载状态、跳数/体积/节点/速率/并发上限与支持的目标/协议/特性列表），不含后端地址或凭证。 |
| `PUT /api/admin/exchange` | 例如 `{"mode":"credential"}`，只更新原生模式。 |
| `POST /api/admin/exchange/credentials` | `{name, rpm, expiresAt}`；名称去空白后 1–64 字符，无控制字符；过期时间须在未来，省略或 `null` 表示永不过期。只在创建时返回 `{token}`。 |
| `PUT /api/admin/exchange/credentials/{id}` / `DELETE /api/admin/exchange/credentials/{id}` | PUT 传 `{"enabled":false}` 或 `{"enabled":true}` 切换状态；DELETE 永久撤销。 |
| `GET /api/admin/exchange/backends` | `items` 含 `id`、`mode`（`auto` / `legacy`）、`autoTransport`（`private_pull` / `native_push` / `legacy`）、`allowLegacy`、`canAllowLegacy`、`callbackBase`、`hasCredential`、`transport`、`mask`、`ruleSnapshot`、`reason`、`checkedAt`，以及 `targets`、`features`、`protocols`、`maxBytes`。无大小时为 `null`，未声明列表为空。原生探测结果和可重试失败缓存约 30 秒，其他检测结果通常缓存 5 分钟；`unknown` 表示尚无有效结果。 |
| `PUT /api/admin/exchange/backends/{id}` | `{allowLegacy, callbackBase, credential}`（传输方式由系统判断，不接受 `mode` 参数）。仅托管/内网后端可设置 `callbackBase`；仅符合条件的第三方公网 HTTPS 后端可设置 `allowLegacy: true`；已验证的原生后端、自身回环、级联环路、超深、已关闭或未就绪的原生转换服务均禁止此项（与非空 `credential` 互斥）；省略 `credential` 保留，空字符串清除，非空须为最多 512 个不含空格的可见 ASCII 字符。 |
| `POST /api/admin/exchange/backends/{id}/probe` | 强制检测。`{"ok":true}` 仅表示检测完成，重新读取后端列表查看能力与原因。 |

## 后端池诊断

常规连接成功只代表后端在线。若网关将自己的公网域名当作后端，浏览器直接查看能力仍可能得到 `ready: true`；网关探测携带 `X-Subgate-Cascade`，同一进程会认出自己的本次标记并阻止回环。请保留该请求头、响应状态及 JSON 正文，不缓存能力响应。不要仅按域名相同判断自指。

后端列表的 `transport` 表示实际选择的传输方式，探测失败不会把 `native_push` 标成 `legacy`。检查 `reason` 和 `checkedAt` 判断是否就绪；修正地址后重新「检测能力」。若所有路径均不可用，原生转换能力响应在 `ready: false` 时可带可选 `reason`（`cascade_loop` 或 `cascade_depth_exceeded`）。上游只接受已知原因，不透传下游地址和错误正文。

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
| 422 `backend_self_reference` | 后端地址指回当前实例。移除该条目或改用另一台独立网关，不能通过传统转发绕过。 |
| 422 / 503 `cascade_loop` | 上下游存在重复实例；逐级检查回指的地址或反代。 |
| 422 / 503 `cascade_depth_exceeded` | 原生级联超过 4 跳；缩短链路或改用更近的私有执行器。 |
| 503 `backend_no_executor` | 远端返回了原生声明但未就绪，检查其私有转换器或下游。 |
| 422 `native_protocol_missing` | 原生转换能力路径不存在或方法不支持，检查服务与反代路径。 |
| 422 `backend_capability_invalid` | 收到重定向、网页或无效能力声明，检查基址、反代路由和响应格式。 |
| 422 `target_unsupported` / `backend_capability_missing` / `rule_snapshot_unsupported` / `rule_dependency_unsupported` | 检查目标、后端能力、规则与依赖；精简为受支持的安全子集，切换为私有回读也不能绕过安全限制。 |
| 422 `unsupported_options` / `rule_not_representable` / `node_not_representable` | 移除不兼容选项，检查是否把规则用于纯节点目标，或选择能完整表达节点、策略和 DNS 的格式。 |
| 422 `insert_unavailable` | 关闭插入选项，或由 A 管理员检查默认节点文件并重启；不能通过请求指定文件。 |
| 429 `rate_limited` / 503 `capacity_exhausted` | 降低请求频率或并发；仅在 `retryable` 为真时退避，优先遵循 `Retry-After`。 |
| 503 `callback_unreachable` / `backend_unavailable` / 504 `backend_timeout` | 检查实际私网路由、回读来源、后端就绪与超时预算，再检测能力。 |
| 503 `backend_auth_required` | 核对远端签发的出站凭证和 HTTPS 目标；不要只按 503 自动重试。 |
| 502 `conversion_result_invalid` / `mask_restore_failed` / `rule_postprocess_failed` | 输出、还原或规则后处理未通过核验。用最小测试样本检查匿名节点是否被改写、回执是否完整及本地规则是否可表示，不要切换到明文重发。 |

## English

**Backend diagnostics.** A direct browser check can succeed even if a gateway points back to itself. Preserve the `X-Subgate-Cascade` header and JSON error status at the reverse proxy. A failed native probe is not a legacy converter. Remove a self-reference or use another instance. A `ready: false` response can include `reason` for a cascade loop or a hop-limit failure. No downstream addresses or free-form messages are forwarded.

**Network capability summary.** Clients reach their local Subgate A over LAN or VPN. A can render unruled Clash/Mihomo, Sing-box, Base64, URI and single-protocol aggregates locally. Extended targets still need conversion even with `raw=1` (skip rules). Private pull and native conversion use the same protected engine. A fetches real sources, compiles rules, verifies the anonymous node order, applies local policies and renders the output. Private executors and public peers process only anonymous nodes. A separate traditional third-party converter may receive source URLs for ordinary unprotected requests, never as a fallback. If clients use B directly, B handles their original URLs.

**A single public backend.** Give local A one HTTPS backend pointing at B. A needs only outbound access to sources, rule dependencies and B, not a local converter or public callback. Check `native_push`, targets and features in the backend pool. B may relay to an HTTPS Subgate C. Relays must support `cascade-v2`; only the terminal gateway needs a private executor. Reverse proxy only B's user listener; never publish all exposed ports with `-P`.

**Wire contract.** `GET /api/exchange/v2/capabilities` advertises readiness, targets, features and limits. `POST /api/exchange/v2/convert` sends uncompressed JSON containing only `version: 2`, a per-request `requestId`, `target`, optional Surge `targetVersion` and canonical masked YAML `sources`, plus a required `cascade` budget. No source URLs, original names, real node credentials, filters, rule files or local mappings go to B. Unsafe extra fields stay local or the job is rejected. Each hop checks the result and returns only `{version, requestId, target, order}`; A requires an exact permutation of anonymous IDs. No scripts, caller-selected files or caller-selected destinations.

**Outputs and checks.** Full profiles use the selected rule, the site default or the first valid rule. If none is available, enter a valid rule URL. Node-only formats and list mode omit rules, including when restored from presets or parsed links. Mellow does not support list mode. Auto detection skips rules for Shadowrocket and V2Ray downloads. Script rewriting (`dev_id`), incompatible Clash Fake-IP policies and unsupported GEOIP/GEOSITE translations are rejected, never silently stripped. A applies supported policies locally before rendering Clash/Mihomo/ClashR, Sing-box, Surge 2–6, Loon, Surfboard, Quan/QuanX or Mellow subsets. For Mihomo-family clients (OpenClash, Mihomo, Clash.Meta, Clash Verge, FlClash, Clash Party, Clash Nyanpasu, ClashX Meta, Sparkle) without `expand=true`, `list=true`, or `new_name=false`, remote allowlisted rulesets are emitted as `type: http`, `behavior: classical`, `format: text` `rule-providers` with `RULE-SET` references instead of flattening every list inline; when DNS leak prevention is enabled, non-`domain` `RULE-SET` entries receive `,no-resolve` and a MetaCubeX `geosite-cn` (`behavior: domain`, `format: mrs`) provider is inserted before `GEOIP,CN` to cover modern domestic domains. Node-only formats and unruled Sing-box can run locally. Unsupported nodes, rules or options may fail; this is not full client parity. The portal requires `POST /api/public/preflight` before link generation, preview or quick import. It returns `{ok:true, target, transport}` on success, not proof of source availability. Aggregates recheck on access: e.g. `?target=surge&ver=5` with rules or `?target=uri&raw=1` without. Optional `EXCHANGE_INSERT_FILE` is read by A once at startup (nonempty regular subscription file, at most 1 MiB). All users of insertion can receive its nodes; never use private nodes. If unavailable, `insert=true` for protected or local jobs returns 422 `insert_unavailable`.

- **Private pull** uses a trusted local converter. Reuse the existing LAN or Docker network. `EXCHANGE_HOST` defaults to `127.0.0.1` outside Docker and `0.0.0.0` in Docker; `EXCHANGE_PORT` defaults to `27104`. Never publish or publicly proxy this port. The backend's `callbackBase` takes precedence over `NODE_MASK_INTERNAL_BASE_URL`; otherwise the gateway uses its bound address or the actual private source IP on the route to that backend. Do not use the display URL or another container's loopback address. Temporary reads are bound to the backend peer IP, so check NAT and routing on `callback_unreachable`.
- **Native conversion** sends canonical masked nodes over HTTPS to a Subgate receiver. The receiver prefers private execution and can relay over configured HTTPS links (four hops maximum). Preserve `X-Subgate-Cascade` on discovery. The negotiated JSON `cascade` object carries opaque per-trace markers, remaining milliseconds and a split work budget, not addresses. Each hop uses its own credential and quotas; anonymous users on a public relay also consume its downstream allowance. Use credential mode to restrict transit. The origin verifies output and restores real values locally. No automatic public callback, unmasked retry or `data:` URI fallback is provided.

**Access and credentials.** The saved conversion API master switch controls native conversion discovery and submission. At first initialization an enabled or unset switch seeds `public`; a closed switch seeds `disabled`. Reopening the switch does not reset this choice. In **Native conversion service**, choose `public`, `credential` or `disabled`. This does not protect ordinary `/sub`. In credential mode, issue a separate credential on the receiver, copy it once and save it as the outbound credential for the sender's HTTPS backend. Do not reuse an admin or third-party backend token. Test a conversion before revoking the old credential: discovery does not authenticate a conversion. Recheck credentials after a backend URL change. Back up SQLite, `db.key` and any configured `SUBGATE_SECRET_KEY`; `exchange_credentials` stores only inbound digests and metadata, while `settings` holds `exchangeMode` and `exchangeBackendSettings` with encrypted outbound credentials.

**Admin API.** Use admin authentication on the admin port. `GET` / `PUT /api/admin/exchange` lists settings (including read-only `runtime` summary with `privateExecutors`, `relaysReady`, `relayCandidates`, `ready` (a private executor or a ready relay exists), private listener address, insert-file status, protocol/target/feature lists and shared limits — no backend addresses or credentials) or changes the mode. `POST /api/admin/exchange/credentials` issues a credential; `PUT` or `DELETE` on `.../credentials/{id}` toggles or revokes it. List backend capabilities with `GET /api/admin/exchange/backends`, update `.../backends/{id}` with `PUT`, then `POST` to `.../backends/{id}/probe` and read the list again for results. Omit `credential` to retain it; send an empty string to clear it.

**Access limits.** Use one `Authorization: Bearer <credential>` header when required. Invalid credentials never fall back to anonymous access. Anonymous requests are limited to 30/min per IP; each credential has its own 1–10000/min limit. Each lane shares eight concurrent slots. General IP and user-agent controls still apply.

The in-flight request body budget is 32 MiB. Native conversion accepts up to 16 sources, 3000 nodes, 8 MiB of source data and a 16 MiB request. Do not send real subscriptions, arbitrary URLs, scripts or raw INI. The sender resolves allowlisted public rule dependencies; credentials do not relax validation. Not all parameters, rules or third-party converters are compatible. For failures, retain `requestId` and `reason`, never credentials or temporary URLs. Retry only when `retryable` is true, respecting `Retry-After` when present.
