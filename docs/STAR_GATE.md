# GitHub Star 验证与订阅地址保护

Subgate 默认在管理端对订阅地址进行**保留域名打码**（数据库始终通过 `db.key` + AES-256-GCM 完整加密保存）。关闭脱敏查看完整明文前，必须先完成 GitHub Star 验证。公开页底部同时常驻「安全与使用须知」入口，提示访客仅使用可信实例。

## 1. 工作机制（内置固定、零配置）

采用 GitHub **OAuth Device Flow**（零 scope、无需 client secret 与回调地址）。验证目标与凭据全部**固定内置于项目代码中，不支持通过后台设置、API 或环境变量覆盖**：

- **内置 Client ID**：固定使用项目内置常量 `PROJECT_CLIENT_ID`。
- **内置仓库**：固定为 `geekMus/subgate`（`clientIdSource` 与 `repoSource` 在状态接口中恒返回 `"builtin"`；历史配置或旧备份中残留的 `starGate.clientId` / `starGate.repo` 在保存设置时自动归零）。
- **交互流程**：在「系统 → 安全与维护 → GitHub Star」（或侧栏「版本信息」弹窗）发起验证 → GitHub 输入设备码授权 → 自动轮询校验 Star 状态（仓库 owner 自动豁免）。
- **头像加载**：验证结果里的 GitHub 头像由后台 `GET /api/admin/star/avatar` 代理并按 6 小时缓存（复用「网络设置」里的出站代理），浏览器只访问本站，后台页面 CSP 维持 `img-src 'self' data:`；后台取不到头像时前端回退为登录名首字母，不出现破图。

## 2. 加密与脱敏规则

生效公式：`实际脱敏 = maskSubscriptionUrls || !isStarVerified`

- 默认 `maskSubscriptionUrls = true`，关闭开关（`PUT /api/admin/subscription-url-mask` 或 `PUT /api/admin/settings`）未完成 Star 验证直接返回 **403**；解除验证或取消 Star 后立即恢复打码。
- 打码覆盖范围：概览排行 `topSubIds`、订阅统计、请求日志（含实时 SSE 与 `matchedRuleValue`）、短链目标、聚合源地址与订阅源抓取日志（日志表仅落库打码地址，读取 `GET /api/admin/aggregation/sources/{id}/logs` 时按 `effective_masked` 动态返回打码或关联订阅源解密后的完整地址，历史与新建日志同时生效且不回写明文）、`url`/`sub_id` 黑名单（含配置导出）。保留协议、域名与无害参数名，敏感路径与参数值替换为 `•••`。
- 落库加密：首次启动在数据库同目录生成 `db.key`（`0600`），AES-256-GCM 密文格式 `enc:v1:<nonce>:<ciphertext>`；密钥损坏或不可读写时拒绝启动。**迁移备份必须同时保留 `db.key`**。
- 检索变化：日志 URL 搜索改为完整地址精确匹配（哈希索引），关键词搜索不再扫描加密 URL 字段。

## 3. 会话持久化、升级迁移与复核

- **永久会话**：新写入的验证结果与加密后的 GitHub token 存于 SQLite `star_sessions` 表，到期标记为永不过期（`SESSION_NEVER_EXPIRES = i64::MAX`，状态接口返回 `expiresAt: null`，管理页显示「永久有效」）。
- **历史会话平滑迁移**：启动时自动执行幂等迁移（`migrate_star_sessions_permanent`），将升级前仍有效的历史 1 年期会话升级为永久有效；已过期记录保持原样不复活、不删除。
- **Cookie 与恢复**：独立 Cookie `sg_star`（`HttpOnly`、`SameSite=Strict`，`Max-Age` 为 10 年）仅作会话索引；重启、清 Cookie 或换浏览器后登录后台会自动从数据库恢复（与 `SESSION_TTL_HOURS` 控制的后台管理登录会话相互独立）。
- **失效条件与每日复核**：仅在用户主动点击「解除验证」、或每日异步单飞复核（距上次校验超过 24 小时）收到 GitHub `401`（授权被撤销）时清除会话；遇到 `403`/`429` 限流或网络异常时保留原状态并退避 15 分钟。

## 4. 常见排障

| 现象 | 原因与处理 |
| --- | --- |
| 提示当前构建未内置 Client ID 或目标仓库 | 仅见于自行魔改裁剪了内置常量的非官方构建，请使用官方镜像 `ghcr.io/geekmus/subgate` |
| 未返回有效设备码 | 无法连接 `github.com` 或触发限流：检查「系统 → 网络设置」出站代理与网络连通性 |
| 仓库不存在或不可访问 | GitHub API 临时限流或网络不可达，稍后重试即可 |
| 重启后变为未验证 | 执行过「解除验证」、GitHub 侧撤销了 OAuth 授权（复核返回 `401`）或 `db.key` 丢失，重新验证即可 |
| 头像显示为首字母占位 | 后台无法取回 GitHub 头像：检查「网络设置」出站代理与 GitHub 可达性；验证状态本身不受影响 |
