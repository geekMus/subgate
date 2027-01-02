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

- **Node masking is on by default**: Use a public Subgate gateway or a trusted private executor without a public callback. Saved settings override `NODE_MASK_ENABLED`. Ordinary third-party converters require an explicit opt-out and may receive the original subscription URL.
- **OpenClash providers**: Full Mihomo profiles expose the final nodes as a named inline provider without changing group membership or publishing upstream URLs. Use `target=mihomo` for unrecognized downloaders. Refresh the whole subscription to update the provider.
- **Subscription links**: A configured public base URL always wins, even on loopback. Only when blank does the console use the browser hostname and the public listener `PORT` for aggregation links and short links. Set an explicit external URL for a proxy with a different host or port. Clash outputs from native conversion keep supported rules in mixed lists and report skipped `URL-REGEX` entries via `X-Subgate-Skipped-Url-Regex`.
- **Listener Isolation**: Public port (default `27100`) exposes `/sub`, compatible conversion routes, native conversion `/api/exchange/v2/*`, short links `/d/<code>`, private aggregation `/agg/<token>`, public portal, `/version`, and `/healthz`. Admin port (default `27101`) isolates the console, `/api/admin/*`, and `/metrics`. The image also declares the private read-back listener (`27104`). Do not publish this port or use `-P` to publish all exposed ports. Public services can be toggled independently.
- **Protection & Audit**: Six blacklist types (IP, CIDR, domain, subscription URL, subscription ID, UA), per-IP and per-subscription rate limiting, auto-ban, trusted-proxy IP resolution, unified SSRF outbound guard, and request/subscription logs (no node payloads or full responses stored).
- **Multi-Backend & Cache**: Weighted round-robin, fastest-first, sticky routing, canary rollout, error-aware retries, circuit breaking, and weight suggestions. In-memory cache with request coalescing and stale-on-error fallback. Traditional forwarding supports cascading another Subgate (max depth 16); native conversion supports up to four HTTPS hops. Backend diagnostics distinguish a self-reference, a cascade loop, a hop limit and an unready peer from protocol and proxy errors.
- **Protected conversion**: Private pull and native conversion over public HTTPS use the same engine. Origin A fetches real subscriptions, processes rules, applies local policies and renders the result. Private executors and public Subgate peers process only anonymous nodes. A verifies the anonymous ID order. Neither discovery nor execution failures allow plaintext fallback. Ordinary unprotected requests can use a separate traditional third-party converter, which may see the source URL.
- **Local A, one public Subgate B**: Add B's HTTPS URL and check its native conversion capabilities for `/sub`, the portal, short links and ruled aggregates. A only needs outbound access to sources, rule dependencies and B, with no local converter or public callback. B can relay to another HTTPS Subgate C. Relays need `cascade-v2`; only the terminal gateway needs a private executor. Anonymous tasks consume downstream quotas; use credential mode for private relays. See the [exchange guide](docs/EXCHANGE.md#english).
- **Capability checks**: The portal checks support before creating links, previewing or launching a client; this does not fetch the source. Native conversion covers subsets of Clash, Sing-box, Surge, Loon, Surfboard, Quan/QuanX, Mellow and node-only formats, not all protocol combinations. Full profiles require a routing rule. Node-only formats and list mode omit rules, as do auto-detected Shadowrocket and V2Ray downloads. Optional `EXCHANGE_INSERT_FILE` is read once at startup (up to 1 MiB); all users of insertion can receive those nodes. Never include private nodes.
- **Subscription Aggregation**: Manage sources (batch import, concurrent refresh, node viewer, traffic/expiry stats, inline card URL) and profiles (filtering, dedup, sorting, region auto-rename, live preview, hide traffic/expiry, block-browser toggle, optional max access count), exported via private `/agg/<token>` with UA detection, direct profile title, `?raw=1`, and rule override; source refresh logs and profile access logs use a unified code-editor viewer, with current-page JSON export for profile logs.
- **Convert an aggregate again**: Paste a local `/agg/<token>` or a local short link pointing directly to it into the portal. Subgate reads the processed nodes locally and applies only the newly selected rule, even on a LAN address. Direct aggregate URLs from other sites follow the normal outbound policy, which blocks private addresses by default. The receiving site sees the link and nodes; remote previews count as downloads on the source site. [Details](docs/EXCHANGE.md#公开页预检与聚合).
- **Rule Center & Inspection**: Visual rule editor, validator, Clash/Mihomo preview, and publishing (unified rule import from project presets, remote URLs, or local JSON, plus JSON rule export from both list and editor); static group deletion and Clash/Mihomo dynamic policies (region groups, hidden groups, direct-only pruning, DNS leak prevention, DNS group-ref sync). The shared inspection report lists the active dynamic policies, explains how they affect conversion, and uses the editor’s URLs for shared local rule sets. The admin editor can inspect unsaved changes. Subgate keeps the latest 20 snapshots on publish/restore with line-level diff and one-click rollback to draft.
- **Public Portal**: Single-page converter with short-link-first output, QR codes, one-click client import, customizable default naming templates, pre-generate subscription quick-check preview, local presets/recent records (no source URLs stored), and manual import guides in both languages with light/dark themes.
- **Data Encryption**: Sensitive subscription URLs (including source refresh logs) and upstream backend tokens are encrypted at rest in SQLite via `db.key` (AES-256-GCM); authenticated admin views always display full plaintext URLs directly.
- **Managed Converters (Docker Only)** support installation, blue-green updates, rollback, automatic updates, and configuration via the Docker Engine API. Managed `subconverter` containers restart by default unless manually stopped. You can change the restart policy in the container settings.
- **Operations & Security**: Argon2 passwords, optional TOTP 2FA (blocks password Bearer auth when enabled), Prometheus `/metrics`, config import/export, storage cleanup, one-click system self-check, and GHCR version checks.
- **Project Rule Catalog (Remote Rules)**: Preset rules live in repository `rules/` (`catalog.json` + `presets/*.ini`) and sync across `main` (stable) / `dev` (test) channels with LF-normalized sha256 verification, content-fingerprint deduplication, TTL/ETag caching, and compile-time embedded offline fallback—rule updates take effect on `main` without a binary release.
- **Region grouping and node naming** are configurable in the rule editor’s Dynamic tab. By default, Subgate keeps original node names and groups nodes by high-confidence server IP locations. Hong Kong, Taiwan and Macau each have their own group. A relay’s entry and exit regions may differ. Choose Entry label to show the entry region alongside the original name or Numbered to assign names by region. Unresolved nodes follow the fallback settings.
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

For restricted deployments, protect `/api/exchange/v2/` at the reverse proxy until credential mode is configured. The conversion master switch also controls native conversion. Native credentials do not protect traditional `/sub`.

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
| [docs/EXCHANGE.md](docs/EXCHANGE.md#english) | Native conversion, private pull, credentials, API limits and diagnostics |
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
