# 运维与发布

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时生效；首次登录后请立即修改）。

## 1. 镜像与版本

- **镜像**：`ghcr.io/geekmus/subgate`（标签 `latest` 与日期版本 `YYYY.MM.DD` / `YYYY.MM.DD.N`，按 `Asia/Shanghai` 计算，`package.json` 不声明 `version`）。
- **四架构清单**：`linux/amd64`、`linux/arm64`（原生 Runner）与 `linux/386`、`linux/arm/v7`（`Dockerfile.cross` 交叉编译 musl），不使用 QEMU。
- **版本注入**：构建参数 `APP_VERSION` / `APP_COMMIT` / `APP_BRANCH` 写入 `/version`、后台版本弹窗与 OCI annotations。本地构建按 `APP_VERSION` → `VERSION` 文件 → 日期 git tag → 当天 `+dev` 解析。

## 2. 发布流程

- **自动发布**（`.github/workflows/publish-image.yml`）：仅监听 `main` 上影响镜像的文件变更（代码、配置、`Cargo.*`、`package.json`、`Dockerfile` 等；纯文档或工作流修改不触发）。流程分五个阶段：① 计算日期版本并校验不回退 → ② `bun run check` 与 `bun run test` → ③ 四平台并行构建并按 digest 推送 → ④ `imagetools` 合成多架构清单，校验四平台、`version`/`latest` 摘要一致及 OCI `version`/`revision` 标注，并输出 `manifest_digest` → ⑤ 严格校验/创建指向 `$GITHUB_SHA` 的版本 Git Tag、生成带多架构摘要与提交链接的发布说明并发布 GitHub Release。
- **阶段 5 的发布说明完全确定性**：由 `scripts/generate-release-notes.ts` 只读取本地 git 提交历史，按本仓库中文 Conventional Commits 的 `type` 与 `scope` 分组（重要与破坏性变更 → 新功能 → 性能改进 → 问题修复 → 优化与改进），`scope` 缺失或未命中时按描述关键词兜底归类；**不调用任何 LLM / 外部 AI 接口**。CLI：`bun run scripts/generate-release-notes.ts --version <VERSION> [--prev-tag <TAG>] [--since-commit <REF>] [--manifest-digest <sha256:...>] [--commit <SHA>] [--repo-url <URL>] [--output <PATH>] [--max-commits <N>]`。无历史标签时可通过手动触发的 `since_commit` 输入指定起始提交，未指定时默认采集最近 20 条非合并提交。
- **Release 与镜像版本严格一一对应**：阶段 5 会拒绝缺失或非法 `manifest_digest`；若同名 Git Tag 已存在但指向其他提交，直接报错中止；Release 固定使用同名 tag 与 `v<VERSION>` 标题，幂等执行 `gh release edit --latest` / `gh release create --verify-tag --latest`。镜像发布成功后即使本阶段失败，重跑工作流即可补齐 Release。
- **`.github/release.yml` 仅作兜底**：用于在 GitHub 网页端手动生成 Release Notes；其分组标题与顺序必须与生成脚本保持一致。
- **手动发布**：在 Actions 页面从 `main` 手动触发 `publish-image.yml`（非 `main` 分支不执行任何 job，同样校验版本号不回退）。
- **PR 构建校验**（`build-image.yml`）：PR 阶段按同样四平台矩阵只构建不推送。

## 3. 容器更新

公开页使用本站内网地址的聚合链接时，无需调整出站策略。跨站聚合与普通订阅共用出站策略，默认拒绝内网地址。升级后，原先单独放行的内网聚合来源不再生效；不要为本站聚合开启全局内网访问。参见[来源限制和计次](EXCHANGE.md#公开页预检与聚合)。

后台「版本信息」弹窗优先通过官方标签通道的本地镜像摘要（`RepoDigests` / 历史提交摘要）与远端 GHCR `HEAD /manifests/<tag>` 的 `Docker-Content-Digest` 比对判定「有更新」，无法获取 Docker 或远端摘要时回退日期版本号比较并显式标注判据与原因；确认有更新后可执行一键容器自更新（含在线备份、失败自动回滚），或手动执行 `docker compose pull && docker compose up -d` 升级。完整步骤、权限要求与最坏情况手动恢复见 [DEPLOY.md](DEPLOY.md#5-升级与回滚)，演练步骤见 [SELF_UPDATE_DRILL.md](SELF_UPDATE_DRILL.md)。

跨版本更新内容由后端 `GET /api/admin/version/notes` 提供（默认 `mode=pending`；管理后台界面仅在存在待更新版本时展示更新日志入口并请求 `current → latest` 区间变更，更新完成后不再弹出“已更新/查看更新日志”横幅或升级后日志入口；若显式传入不可解析的起点或终点版本号则返回空列表而非历史全量），来源是 GitHub Releases 列表：内存 + SQLite `version.release_notes_cache` 双层缓存、ETag 条件请求（304 只刷新时间戳）、10 分钟 TTL；拉取失败时保留旧缓存并标记 `stale`。返回内容会按语言裁剪并剥离「镜像与安装」「镜像与校验」段落，破坏性变更单独标记；`/api/admin/version/check` 仅在存在与目标镜像标签严格一致的 Release 时返回摘要字段。后端仍保留 `version.last_running` / `version.upgraded_from` / `version.whats_new_dismissed`、`mode=since_last` 与 `POST /api/admin/version/whats-new/ack` 以兼容现有 API。可选设置 `SUBGATE_GITHUB_TOKEN` 提高 GitHub API 速率限制，未设置时匿名访问。

## 4. 托管转换器运维

- **镜像白名单**：仅支持托管 `asdlokj1qpi23/subconverter`（允许自定义标签与镜像加速前缀），其他来源拒绝安装。
- **重启策略**随实例保存。新安装默认使用 `unless-stopped`。提交 `dockerConfig` 时，省略 `restartPolicy` 或留空会采用此默认值。仅修改自动更新设置时会保留原策略。旧版未指定策略的容器会在下次重建时启用新默认值。
- **蓝绿更新与回滚**：重命名旧容器 → 建新容器 → 健康检查 → 切换托管后端并清缓存 → 删除旧容器；任一步失败自动恢复旧容器；成功后保留上一镜像 ID 支持一键回滚。
- **自动更新**：按 `CONVERTER_AUTO_UPDATE_CHECK_SEC` 定时检查，也可在页面或 `POST /api/admin/converters/auto-update/run` 手动触发。
- **托管后端**：`source=managed` 由实例接管，后端池禁止直接改地址/Token 或删除；卸载请在「托管转换器」页操作（不删除镜像），异常未绑定可调用 `POST /api/admin/converters/{id}/bind-backend`。

| 界面选项 | Docker 参数 | 容器退出后的行为 |
| --- | --- | --- |
| 除非手动停止，否则重启（默认） | `unless-stopped` | 自动重启。手动停止后，即使 Docker 重启也会保持停止。 |
| 失败后重启 | `on-failure` | 仅在退出码非零时重启。 |
| 始终重启 | `always` | 自动重启。手动停止后，下次 Docker 启动时会再次运行。 |
| 不重启 | `no` | 退出后保持停止，需手动启动。 |

### 4.1 私有回读与原生转换巡检

1. 更新或切换网络后，在「后端池 → 交换能力」保存配置再点「检测能力」。私有回读用合成样本检查双向可达性；原生转换检测只读取能力声明并检查本地凭证配置，不能证明远端接受该凭证。普通健康检查通过也不代表支持原生转换。若显示「自身实例」，检查域名或反代是否指回当前进程，移除该后端或改用独立实例；不要改成传统转发绕过。区分多级环路、超过 4 跳、无执行器与代理响应异常，见[交换诊断](EXCHANGE.md#后端池诊断)。
2. 用不含真实订阅信息的受控样本验证实际转换，再切换流量或撤销旧凭证。关注 `reason`、`retryable` 和 `requestId`，不要把凭证、订阅内容或临时回读地址写入排错记录。
3. 回读异常先核对网关和后端的实际私网 IP、回读端口与来源地址；不要发布 `27104` 或改用公网回调。凭证迁移、容量限制与错误对照见 [EXCHANGE.md](EXCHANGE.md)。
4. 单一公网 B 部署：确认 A 自动识别 `native_push`，记录目标、特性和大小上限。A 无需本地转换器或公网回调。若 B 只配置 C，从末端向前逐级检查私有回读、中继的 `cascade-v2` 以及各段出站凭证。`GET /api/admin/exchange` 的 `runtime` 中，`privateExecutors` 和 `relaysReady` 任一大于零即 `ready: true`；仅有 `relayCandidates` 不代表就绪。确认反代保留 `X-Subgate-Cascade` 且不缓存探测。超过 4 跳、环路或预算不足时检查路由；探测、鉴权、提交或回执校验失败均不得降级为明文转发。
5. 分别验证 A 的普通转换、公开页、短链和带规则聚合；预检成功不表示已拉源。用受控样本区分本地纯节点直出与需要 B 的规则任务。遇 `insert_unavailable` 时检查 A 的 `EXCHANGE_INSERT_FILE` 是否为启动时可读的非空普通订阅文件（≤ 1 MiB），禁止放私人节点。文件更新后重启，修改 Compose 环境变量后重建容器。

## 5. 分支与 GitHub Actions 规则

- 长期分支仅保留 `main`（受保护发布分支，仅 PR 合入）与 `dev`（开发主线）。合并 `main` 后由 `sync-main-to-dev.yml` 自动同步回 `dev`；PR 需通过 `main-inclusion.yml` 与 `quality-checks.yml`。
- 仓库工作流清单：`quality-checks.yml`、`build-image.yml`、`main-inclusion.yml`、`sync-main-to-dev.yml`、`publish-image.yml`、`cleanup-obsolete-workflow-runs.yml`。
- **修改工作流必读 [AGENTS.md](../AGENTS.md)**：
  1. 除 `quality-checks.yml`、`main-inclusion.yml`、`sync-main-to-dev.yml` 外，须配置 `workflow_dispatch`；禁止 `tags` 自动触发。
  2. 正式发布 job 必须具备 `main` 分支保护；`cleanup-obsolete-workflow-runs.yml` 仅限 `schedule` 与 `workflow_dispatch`。
  3. 顶层必须配置并发隔离：`group: ${{ github.workflow }}-${{ github.ref }}`、`cancel-in-progress: true`。
  4. 修改后执行 `bun run check:workflows` 验证。

## 6. 项目规则目录与自更新

### 6.1 项目规则目录（远程规则）

| 项 | 说明 |
| --- | --- |
| 目录 | `rules/presets/<id>/manifest.json` 配合 `routing.ini` 或 `rules.list`，统一生成 `rules/catalog.json` |
| 通道 | `main` → 稳定版（stable）；`dev` → 开发版（test） |
| 路由 | `/__sg/rules/<id>.ini`（稳定版）、`/__sg/rules/<id>--dev.ini`（开发版） |
| 校验 | 规则内容 sha256（按 LF 归一化）必须与 `catalog.json` 一致；分流规则 ≤ 2 MB、规则集 ≤ 1 MB，单次刷新总量 ≤ 16MB |
| 缓存 | TTL 默认 1800s + ETag；失败保留旧缓存并标记 `stale`，从未成功过则回落编译期内嵌副本 |
| 接口 | `GET /api/admin/project-rules`、`POST /api/admin/project-rules/refresh`、`POST /api/admin/project-rules/apply`、`POST /api/admin/project-rules/remove`、`GET /api/public/project-rules`（仅稳定版） |

环境变量：`PROJECT_RULES_ENABLED`、`PROJECT_RULES_SOURCE`（auto / mirror / self_hosted / custom）、`PROJECT_RULES_CUSTOM_BASE_URL`（仅 http/https，拒绝回环与内网）、`PROJECT_RULES_INCLUDE_TEST`、`PROJECT_RULES_TTL_SECS`。

维护时按[预设维护指南](../rules/README.md)修改预设目录，运行 `bun run rules:catalog`，提交清单和正文。`bun run check:rules` 检查清单是否同步，`cargo test` 验证内嵌正文与依赖。

配置入口统一：项目规则只在 `rules/` 维护一份；规则管理页通过顶部「导入规则」弹窗（「项目预设」页签）动态加载并导入，公开服务配置单项「规则地址」支持下拉选择项目预设，而「导入规则配置」弹窗通过 `GET /api/admin/remote-config-presets` 下拉选择 `rules/cm-acl-rule-configs.json` 的仓库 RAW 地址（可通过 `REMOTE_CONFIG_PRESET_RAW_BASE` 覆盖）。

### 6.2 容器自更新进度

- 触发后立即在服务器后台异步执行：`POST /api/admin/version/self-update/start` 仅完成本地准入校验与初始状态落盘后即返回 `202 Accepted`（`phase: "preparing"`），GHCR 标签解析、镜像拉取、摘要校验、数据库在线备份和更新助手启动均在后台任务中独立运行，断开页面或刷新浏览器不会中止任务。
- 进度与日志持久化在 `self-update.json`，前端通过共享状态与 `sessionStorage` 跟踪本轮 `runId`：更新进行中时顶部横幅与侧栏持续提示，刷新页面或关闭再打开弹窗均会自动接管轮询并展示完整执行步骤日志；终态结果仅向发起/跟踪该轮次的页面回显一次，不再回放旧历史。
- 阶段顺序：准备 → 拉取镜像 → 备份数据库 → 启动助手检查 → 停止旧容器 → 备份旧容器 → 创建新容器 → 启动 → 健康检查 → 完成。
- 阶段状态来自后端真实 `phase`（含显式 `preparing` / `pulling` / `backing_up`），前端不再依赖步骤文本猜测。

