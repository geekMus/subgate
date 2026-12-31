<p align="center">
  <img src="src/web/assets/brand-mark.svg" width="96" height="96" alt="Subgate logo">
</p>

<h1 align="center">Subgate</h1>

<p align="center"><strong>An independent subscription conversion protection gateway and operations console compatible with the subconverter protocol.</strong></p>

<div align="center">

[![Docker Image](https://img.shields.io/badge/ghcr.io-geekmus%2Fsubgate-2496ed?style=flat-square&logo=docker&logoColor=white)](https://github.com/geekMus/subgate/pkgs/container/subgate)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-edition%202024-ce422b?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?style=flat-square&logo=vue.js&logoColor=white)](https://vuejs.org)
[![TypeScript](https://img.shields.io/badge/TypeScript-6-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Bun](https://img.shields.io/badge/Bun-1.3-f472b6?style=flat-square&logo=bun&logoColor=white)](https://bun.sh)

[中文](README.md) | **English**

</div>

---

Subgate sits between clients and `subconverter` as a single-process, three-listener Rust binary with embedded Vue 3 assets. The public listener serves conversion endpoints and the public portal; the admin listener serves the console, admin APIs, and metrics. Runtime settings live in SQLite. Bilingual (zh/en) with light/dark themes.

## Key Features

- **Subscription links**: With a blank or loopback public base URL, the console uses the browser hostname and the public listener `PORT` for aggregation links and short links. Set an explicit external URL for a proxy with a different host or port. Native v2 Clash outputs keep supported rules in mixed lists and report skipped `URL-REGEX` entries via `X-Subgate-Skipped-Url-Regex`.
- **Listener Isolation**: Public port (default `27100`) exposes `/sub`, compatible conversion routes, native exchange v1/v2, short links `/d/<code>`, private aggregation `/agg/<token>`, public portal, `/version`, and `/healthz`. Admin port (default `27101`) isolates the console, `/api/admin/*`, and `/metrics`. The image also declares the private read-back listener (`27104`). Do not publish this port or use `-P` to publish all exposed ports. Public services can be toggled independently.
- **Protection & Audit**: Six blacklist types (IP, CIDR, domain, subscription URL, subscription ID, UA), per-IP and per-subscription rate limiting, auto-ban, trusted-proxy IP resolution, unified SSRF outbound guard, and request/subscription logs (no node payloads or full responses stored).
- **Multi-Backend & Cache**: Weighted round-robin, fastest-first, sticky routing, canary rollout, error-aware retries, circuit breaking, and weight suggestions. In-memory cache with request coalescing and stale-on-error fallback. Traditional forwarding supports cascading another Subgate (max depth 16); native v2 supports up to four HTTPS hops while v1 remains single-hop. Backend diagnostics distinguish a self-reference, a cascade loop, a hop limit and an unready peer from protocol and proxy errors.
- **Local A, one public Subgate B**: Set B's HTTPS URL as A's only backend, choose `native_push` and check for v2. B can use a private converter or just another HTTPS Subgate C. Relays need `cascade-v2`; only the final gateway needs a private executor. No callback to A is needed. Public requests can use B's downstream allowance; use credential mode for restricted deployments. A fetches sources, runs eligible jobs locally or sends only canonical masked nodes, target and bounded routing metadata. B returns an anonymous ID order. A verifies it, applies local policies and renders `/sub`, portal, short-link and ruled aggregate results. Automatic HTTPS discovery failures do not authorize URL forwarding; explicitly choose `legacy` for traditional HTTPS converters. V1 remains limited to verifiable Clash/Mihomo/ClashR snapshots. See the [exchange guide](docs/EXCHANGE.md#english).
- **Capability checks**: The portal checks support before creating links, previewing or launching a client; this does not fetch the source. V2 covers subsets of Clash, Sing-box, Surge, Loon, Surfboard, Quan/QuanX, Mellow and node-only formats, not all protocol combinations. The public converter requires a routing rule. Use the direct API or admin aggregation export for node-only output. Optional `EXCHANGE_INSERT_FILE` is read once at startup (up to 1 MiB); all users of insertion can receive those nodes. Never include private nodes.
- **Subscription Aggregation**: Manage sources (batch import, concurrent refresh, node viewer, traffic/expiry stats, inline card URL) and profiles (filtering, dedup, sorting, region auto-rename, live preview, hide traffic/expiry, block-browser toggle, optional max access count), exported via private `/agg/<token>` with UA detection, direct profile title, `?raw=1`, and rule override; source refresh logs and profile access logs use a unified code-editor viewer, with current-page JSON export for profile logs.
- **Rule Center & Inspection**: Visual rule editor, validator, Clash/Mihomo preview, and publishing (unified rule import from project presets, remote URLs, or local JSON, plus JSON rule export from both list and editor); static group deletion and Clash/Mihomo dynamic policies (region groups, hidden groups, direct-only pruning, DNS leak prevention, DNS group-ref sync); shared inspection report for admin and public portal; keeps the latest 20 snapshots on publish/restore with line-level diff and one-click rollback to draft.
- **Public Portal**: Single-page converter with short-link-first output, QR codes, one-click client import, customizable default naming templates, pre-generate subscription quick-check preview, local presets/recent records (no source URLs stored), and manual import guides in both languages with light/dark themes.
- **Data Encryption**: Sensitive subscription URLs (including source refresh logs) and upstream backend tokens are encrypted at rest in SQLite via `db.key` (AES-256-GCM); authenticated admin views always display full plaintext URLs directly.
- **Managed Converters (Docker Only)**: Install, blue-green update, roll back, auto-update, and configure managed `subconverter` containers via Docker Engine API.
- **Operations & Security**: Argon2 passwords, optional TOTP 2FA (blocks password Bearer auth when enabled), Prometheus `/metrics`, config import/export, storage cleanup, one-click system self-check, and GHCR version checks.
- **Project Rule Catalog (Remote Rules)**: Preset rules live in repository `rules/` (`catalog.json` + `presets/*.ini`) and sync across `main` (stable) / `dev` (test) channels with LF-normalized sha256 verification, content-fingerprint deduplication, TTL/ETag caching, and compile-time embedded offline fallback—rule updates take effect on `main` without a binary release.
- **Granular Region Groups**: Dynamic policies use only high-confidence server IP locations, never node names, flags or legacy aliases. Hong Kong, Taiwan and Macau remain separate. Unresolved nodes follow the fallback settings. A relay server may not be the actual exit.
- **Container Self-Update**: One-click upgrades for official `ghcr.io/geekmus/subgate` containers from the console Version dialog—with online SQLite backup, tag-to-digest verification, `HostConfig.Binds` container recreation, dual-port health checks, staged progress (automatically resumed across page refreshes while active, cleared after terminal states), and automatic rollback on failure; falls back to manual upgrade commands when Docker access is unavailable.

## Screenshots

### Desktop

| | |
| --- | --- |
| <img src="docs/screenshots/zh/desktop/portal-light.png" width="520" alt="Portal · light"><br>Portal · light | <img src="docs/screenshots/zh/desktop/portal-dark.png" width="520" alt="Portal · dark"><br>Portal · dark |
| <img src="docs/screenshots/zh/desktop/overview.png" width="520" alt="Overview"><br>Overview | <img src="docs/screenshots/zh/desktop/logs.png" width="520" alt="Request logs"><br>Request logs |
| <img src="docs/screenshots/zh/desktop/subscriptions.png" width="520" alt="Subscriptions"><br>Subscriptions | <img src="docs/screenshots/zh/desktop/aggregates.png" width="520" alt="Aggregation"><br>Aggregation |
| <img src="docs/screenshots/zh/desktop/backends.png" width="520" alt="Backends"><br>Backends | <img src="docs/screenshots/zh/desktop/converters.png" width="520" alt="Converters"><br>Converters |
| <img src="docs/screenshots/zh/desktop/rules.png" width="520" alt="Rules"><br>Rules | <img src="docs/screenshots/zh/desktop/nodemask.png" width="520" alt="Node masking"><br>Node masking |
| <img src="docs/screenshots/zh/desktop/settings.png" width="520" alt="Protection & logs"><br>Protection & logs | <img src="docs/screenshots/zh/desktop/blacklist.png" width="520" alt="Blacklist"><br>Blacklist |
| <img src="docs/screenshots/zh/desktop/public-page-light.png" width="520" alt="Public config · light"><br>Public config · light | <img src="docs/screenshots/zh/desktop/public-page-dark.png" width="520" alt="Public config · dark"><br>Public config · dark |
| <img src="docs/screenshots/zh/desktop/system.png" width="520" alt="Security & Maintenance"><br>Security & Maintenance | <img src="docs/screenshots/zh/desktop/login.png" width="520" alt="Login"><br>Login |

### Mobile

| <img src="docs/screenshots/zh/mobile/portal-light.png" width="150" alt="Portal · light"><br>Portal · light | <img src="docs/screenshots/zh/mobile/portal-dark.png" width="150" alt="Portal · dark"><br>Portal · dark | <img src="docs/screenshots/zh/mobile/overview.png" width="150" alt="Overview"><br>Overview | <img src="docs/screenshots/zh/mobile/logs.png" width="150" alt="Request logs"><br>Request logs |
| --- | --- | --- | --- |
| <img src="docs/screenshots/zh/mobile/aggregates.png" width="150" alt="Aggregation"><br>Aggregation | <img src="docs/screenshots/zh/mobile/rules.png" width="150" alt="Rules"><br>Rules | <img src="docs/screenshots/zh/mobile/backends.png" width="150" alt="Backends"><br>Backends | <img src="docs/screenshots/zh/mobile/login.png" width="150" alt="Login"><br>Login |


## Quick Start

> Default admin password: `password` (used when `ADMIN_PASSWORD` is unset; change it immediately after first login under **System → Security & Maintenance**).

### Docker Compose (Recommended)

```bash
docker compose up -d
```

- Public portal: `http://<host>:27100/`
- Conversion endpoint: `http://<host>:27100/sub?target=clash&url=...`
- Admin console: `http://127.0.0.1:27101/admin/` (loopback only by default; use SSH port forwarding remotely)

Before upgrading a restricted service, protect both `/api/exchange/v1/` and `/api/exchange/v2/` at the reverse proxy. Both versions share the conversion master switch and native access mode. Native credentials do not protect traditional `/sub`.

The backend pool starts empty—install a managed converter or add an external backend in the console. `docker-compose.yml` mounts `docker.sock` by default (host root equivalent); remove it if unused or layer `docker-compose.managed.yml` for a restricted proxy. See [docs/DEPLOY.md](docs/DEPLOY.md).

### From Source

Requires Bun ≥ 1.3.14 and Rust stable (edition 2024):

```bash
bun install --frozen-lockfile
bun run dev   # dev default admin password: pw
```

See [docs/development.md](docs/development.md).

## Image & Compatibility

- **Image**: `ghcr.io/geekmus/subgate:latest` (date tags `YYYY.MM.DD[.N]` in `Asia/Shanghai`)
- **Architectures**: `linux/amd64`, `linux/arm64`, `linux/386`, `linux/arm/v7` (no QEMU)
- **Browsers**: Chrome / Edge 94+, Firefox 93+, Safari 15.4+

## Documentation

| Document | Description |
| --- | --- |
| [docs/DEPLOY.md](docs/DEPLOY.md) | Production deployment, Docker Compose / `docker run`, OpenClash Fake-IP, reverse proxy, upgrades |
| [docs/GUIDE.md](docs/GUIDE.md) | Ports, endpoints, env vars, features, admin API, metrics, backup & migration |
| [docs/RULE_ENGINE.md](docs/RULE_ENGINE.md) | Layered rule orchestration, static group deletion, dynamic post-processing |
| [docs/operations.md](docs/operations.md) | Releases, container updates, managed converter ops, GitHub Actions |
| [docs/SELF_UPDATE_DRILL.md](docs/SELF_UPDATE_DRILL.md) | Real-Docker container self-update drill checklist (upgrade, rollback, disconnect & rejection matrix) |
| [docs/development.md](docs/development.md) | Local dev setup, commands, quality gates, frontend conventions, layout |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Contribution workflow, commit style, PR checklist |
| [SECURITY.md](SECURITY.md) | Security boundaries and vulnerability reporting |

Full index: [docs/README.md](docs/README.md).

## Disclaimer & License

Subgate is independently designed and implemented, with no affiliation or endorsement from upstream `subconverter` or community image maintainers. Use in compliance with local laws and keep the admin port, database, and Docker socket on trusted networks. Licensed under [MIT](LICENSE); third-party notices in [NOTICE](NOTICE).

---

## Star History

<a href="https://star-history.com/#geekMus/subgate&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
  </picture>
</a>

---

<div align="center">

**If this project helps you, consider giving it a Star ⭐**

</div>
