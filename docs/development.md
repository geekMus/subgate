# 开发指南

动手前请先阅读 [AGENTS.md](../AGENTS.md)；修改工作流前同时阅读 [operations.md](operations.md)。

> 初始管理密码：release / Docker 为 `password`，本地开发模式（debug）为 `pw`（未设置 `ADMIN_PASSWORD` 时生效）。

## 1. 环境与启动

依赖：Bun ≥ 1.3.14、Rust stable（edition 2024）、Docker（可选）。

```bash
git clone git@github.com:geekMus/subgate.git
cd subgate
bun install --frozen-lockfile
bun run dev
```

`bun run dev` 默认使用以下五个端口：
- `http://127.0.0.1:27100`：公网入口（反代公开页 Vite）
- `http://127.0.0.1:27101/admin/`：管理后台与 API（跳转管理端 Vite）
- `http://127.0.0.1:27102` / `27103`：管理端 / 公开页 Vite 热更新
- `127.0.0.1:27104`：Rust 私有回读监听（`EXCHANGE_HOST` / `EXCHANGE_PORT`），不接 Vite、不向公网发布。见 [EXCHANGE.md](EXCHANGE.md)。

前端改动热更新，Rust 改动自动重编重启。将 `DEV_FRONTEND_URL` / `DEV_PUBLIC_URL` 设为空可验证内嵌产物；仅本机访问可设 `ADMIN_HOST=127.0.0.1`。

需要在不启动 Rust 后端与 Docker 的情况下查看界面（例如托管转换器列表）时，运行 `bun run dev:mock`：脚本在 `127.0.0.1:27101` 提供固定 mock API（3 个示例托管实例、检查更新/更新/卸载等交互），并启动管理端 Vite；打开 `http://127.0.0.1:27102/admin/#converters` 即可。该命令占用 27101/27102 端口，与 `bun run dev` 二选一。

## 2. 常用命令与提交前闸门

| 命令 | 作用 |
| --- | --- |
| `bun run dev` | 前后端一键开发 |
| `bun run dev:mock` | 仅前端联调：mock API + 管理端 Vite（不需要 Docker） |
| `bun run build:web` / `build:server` / `build` | 构建前端 / Rust release / 全量构建 |
| `bun run typecheck` | `vue-tsc --noEmit` |
| `bun run check:i18n` / `check:workflows` | i18n 完整性与工作流规则校验 |
| `bun run check:rust` | `cargo clippy --all-targets -- -D warnings` |
| `bun run check` | i18n + workflows + typecheck + build:web |
| `bun run test` | `cargo test`（前端单测运行 `bun test tests`；根目录裸跑 `bun test` 会扫到 `target/bench/` 下第三方 vendored 测试，需带 `tests` 路径限定） |

> `rust-embed` 在编译期嵌入 `dist/web` 与 `dist/public`，干净检出须先运行 `bun run build:web` 再跑 `cargo test` 或 `cargo build`。

提交前必须全部通过：

```bash
bun run check && bun run check:rust && bun run test
```

### 2.1 原生 v2 与预检回归

- `server/exchange/planner.rs` 供预检和执行共用；`native.rs` 负责 v2/v1 发现和接收额度，`v2.rs` 校验匿名节点与回执。`origin.rs`、`server/node_mask/v2.rs`、`rules/local.rs` 和 `formats/` 在 A 处理节点、规则与目标渲染。`EXCHANGE_INSERT_FILE` 只读启动配置，测试只用可公开的合成节点。
- `bun test ./tests` 覆盖公开页旧站识别、预检失败和取消、规则冲突及聚合 URL。构建前端后运行 `cargo test exchange`、`cargo test node_mask` 检查 Rust 子集，完整闸门仍按上表执行。检查 v2 POST 中不含原名、订阅 URL、规则、筛选器或恢复映射；拒绝未知、重复、缺失 ID 和错误请求 ID，不接受脚本、客户端文件引用或客户端指定的下一跳。`cargo test app::tests::exchange_v2::cascade` 使用独立实例和回环 HTTPS 覆盖逐跳鉴权、混合池故障切换、环路与深度边界。
- HTTPS 集成测试只在回环上使用临时证书及测试客户端的专用信任配置，模拟 v2、错误回执和仅 v1 的接收端。**不修改生产信任库，不关闭 TLS 校验**。格式样例覆盖的是可表示子集，不等同所有版本的客户端实测，详见 [EXCHANGE.md](EXCHANGE.md)。

## 3. 前端约定

- **国际化**：组件使用 `@shared/i18n` 的 `t("common.save")`、`t("common.itemCount", { count })`。键为稳定的 `业务域.语义名`，类型由中文资源推导；不要把中文句子、行号或文件编号当键。改文案只改资源，不改调用方。
  - 先查已有键。两端共用放 `src/shared/i18n/`，后台或公开页专用放 `src/web/i18n/`、`src/public/i18n/`。同一含义只定义一次；在对应 `zh/<域>.json` 和 `en/<域>.json` 维护相同键。英文复数使用 `{count} item|{count} items`，每一支都要保留占位符。说明文字需原样展示 `{date}` 等语法时使用 `literalMessage("publicPage.namingHint")`，不参与插值。
  - 新业务域在同目录的 `zh.ts` 与 `en.ts` 分别导出；入口只引入本端及共享资源，英文首次切换时动态加载。公开页复用的后台组件必须用共享词条，更新 `scripts/i18n/scan.ts` 的跨入口范围。
  - Rust 在 `server/i18n/` 按业务维护中英文对，位置参数模板在 `templates.json`，保留占位符顺序；新增文件在 `server/i18n.rs` 注册。相同英文的反向查找与相同优先级的模板均按首次命中处理。
  - `bun run check:i18n` 检查调用归属、两种语言完整性、重复/未使用文案、占位符及后端覆盖；`bun test ./tests` 覆盖语言切换与公开接口错误映射。
- **移动端输入法**：非文本交互不得触发可编辑输入框聚焦或弹出软键盘；禁用 `autofocus`；选择器统一经 `src/web/touchInputGuard.ts` 守卫。
- **弹出层间距**：所有锚定弹层与触发元素间距统一为 `8px`（`POPUP_OFFSET` / `--st-popup-offset` / `--pub-popup-offset`）。
- **界面验收**：检查桌面（≥1024px）、平板（640–1023px）、手机（≤639px）及亮/暗主题，确认无挤压、无滚动链异常且移动端非文本点击不聚焦输入框。

## 4. 目录结构

| 目录 | 内容 |
| --- | --- |
| `server/` | Rust 后端（`app.rs`、`admin.rs`、`config.rs`、`db.rs`、`secure_store.rs`、`rule_center.rs`、`region_policy.rs`、`exchange/`、`node_mask.rs`、`aggregation.rs`、`converters.rs`、`docker.rs`、`self_update.rs`、`net_guard.rs`、`net_proxy.rs` 等）及单元/集成测试 |
| `src/web/` | 管理后台 Vue 3 页面、组件与样式 |
| `src/public/` | 公开转换页 Vue 3 独立应用 |
| `src/shared/` | 前后端共享类型、i18n 与 Markdown 渲染 |
| `scripts/` | 开发启动与 `check-i18n` / `check-workflows` 校验脚本（含 `test-url-scheme.ts`） |
| `tests/` | 前端单元测试（`bun test tests`，如 `log-code-highlight.test.ts`、`rule-preset-match.test.ts`） |
| `docs/` | 部署、使用、规则引擎与运维文档 |

## 5. 分支与提交

- 长期分支仅 `main` 与 `dev`；所有改动在 `dev` 进行，`main` 仅通过 PR 合入。
- 提交格式采用中文 Conventional Commits：`type(scope): 中文描述`。改动行为、环境变量、API 或工作流时须在同一提交同步更新对应文档。
