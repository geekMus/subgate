# 部署指南

Subgate 在一个进程中分别监听公网、管理和私有回读端口，推荐使用 GHCR 多架构镜像 `ghcr.io/geekmus/subgate:latest`（支持 `linux/amd64`、`linux/arm64`、`linux/386`、`linux/arm/v7`）。

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时生效；首次登录后请立即修改）。
> 忘记密码可执行 `subgate set-admin-password`（Docker 内：`docker exec -it subgate subgate set-admin-password`）。

## 1. Docker Compose（推荐）

```bash
# 可选：cp .env.example .env 按需调整端口与时区
docker compose up -d
```

默认配置说明：
- 公网入口：`0.0.0.0:27100`；管理后台：`127.0.0.1:27101`（仅回环，远程用 `ssh -L 27101:127.0.0.1:27101 user@server`）。
- 私有回读：容器内 `0.0.0.0:27104`，不发布宿主机端口，不为回读新增网络。只让可信转换器访问该端口。
- 持久化：`./data:/data` 保存 `subgate.db` 与加密密钥 `db.key`。
- 托管转换器：默认读写挂载 `/var/run/docker.sock`，自动检测 Docker 与网络。首次启动后端池为空，请登录后台安装托管转换器或添加外部后端。

**Docker 权限加固**：挂载 `docker.sock` 等同宿主机 root 权限。不需要托管转换器时直接删除该卷挂载；需降低权限时叠加受限代理层（需 Docker Compose v2.24+）：

```bash
docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
```

## 2. 直接使用 `docker run`

镜像默认配置为 `HOST=0.0.0.0`、`PORT=27100`、`ADMIN_HOST=0.0.0.0`、`ADMIN_PORT=27101`、`EXCHANGE_HOST=0.0.0.0`、`EXCHANGE_PORT=27104`、`DATA_DIR=/data`、`TZ=Asia/Shanghai`。原生与交叉构建镜像均声明 `EXPOSE 27100 27101 27104`（TCP），不声明 `VOLUME`。

**声明不等于发布。** `EXPOSE` 记录镜像默认端口，不会自行创建宿主机映射，也不会限制同网络容器访问。不要使用 `docker run -P` 或面板的「发布所有端口」。覆盖端口环境变量时，实际监听会变化，镜像元数据不随之更新。请按实际监听配置映射，并使用宿主机 bind mount 持久化 `/data`：

```bash
mkdir -p /opt/subgate/data
docker run -d --name subgate --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock:rw \
  ghcr.io/geekmus/subgate:latest
```

在 DPanel / Portainer 中，删除自动预填的 `27104` 端口映射行，不要只清空宿主机端口。为 `27100` 指定固定宿主机端口，管理口 `27101` 绑定 `127.0.0.1`，并按需以读写（rw）挂载 `/var/run/docker.sock`。

## 3. OpenClash / Fake-IP 环境

宿主机开启 Fake-IP 时，容器继承宿主机 DNS 会解析出 `198.18.0.0/15` 等合成地址，若容器未走代理网络会导致抓取失败。优先在 Compose 中为容器指定真实 DNS（或在 `docker run` 加 `--dns 223.5.5.5 --dns 119.29.29.29`）：

```yaml
services:
  subgate:
    dns:
      - 223.5.5.5
      - 119.29.29.29
```

验证：`docker exec subgate getent hosts raw.githubusercontent.com` 返回真实公网 IP 即生效。若 53 端口被劫持，改为在后台「系统 → 网络设置」配置宿主机代理地址（如 `http://<宿主机IP>:<端口>` 或 `socks5h://...`）。托管转换器实例也可单独配置 DNS。

## 4. 反向代理与安全边界

- **只反代公网端口（27100）**：前置 HTTPS；管理口（27101）禁止暴露到公网或被公网反代转发。
- **规则文件分享**需将 `/rules/` 和 `/rulesets/` 下的 GET、HEAD 请求转发至公网端口。`PUBLIC_BASE_URL` 填写站点对外提供服务的 HTTPS 地址。反代应尊重源站的缓存重验要求，确保关闭分享后立即生效。
- **真实客户端 IP**：在后台「安全 → 防护与日志」开启反代透传，并按精确 IP/CIDR 配置可信代理（默认 `127.0.0.1,::1`），同时在代理层清理客户端伪造的转发头。
- **上游隔离**：外部 `subconverter`（25500）仅监听内网或本机。
- **私有回读**：`EXCHANGE_HOST` 在普通主机默认 `127.0.0.1`，检测到 `/.dockerenv` 时默认 `0.0.0.0`，`EXCHANGE_PORT` 默认 `27104`。这一路只监听 HTTP，不要添加端口映射或公网反代。使用 `host` 网络时必须按宿主机实际情况限制监听地址和来源。
- **容器互通**：让网关和转换器复用已有可信 Docker 网络。通常留空回读基址，网关按到该后端的路由选取自己的实际私有 IP。多网卡需要指定时，在「转换 → 后端池 → 交换能力」填写 `callbackBase`（优先于全局 `NODE_MASK_INTERNAL_BASE_URL`），例如 `http://172.18.0.2:27104`，替换为实际网关地址。不要填 `0.0.0.0`、另一个容器内的 `127.0.0.1` 或公网展示地址。回读失败不会自动改用公网。
- **原生转换**：公网 B 的 HTTPS 反代允许 `GET /api/exchange/v2/capabilities` 和 `POST /api/exchange/v2/convert`。保留 `Authorization` 和探测头 `X-Subgate-Cascade`，允许最大 16 MiB 的未压缩 JSON 正文，不缓存、不记录请求体、完整查询串或凭证。网关间无需访问对方的 `27104`，不用时可在后台单独关闭入站原生转换。
- **密钥与备份**：`subgate.db` 必须与同目录 `db.key` 一并备份；如设置了 `SUBGATE_SECRET_KEY` 也须保持不变，否则已加密字段无法解密。

### 4.1 本地 A 只使用一台公网 B

B 可配置可信私有执行器，或只配置下一台 HTTPS Subgate C。级联时从末端开始逐级检测；中继支持 `cascade-v2`，仅末端需要私有执行器和私有回读。B、C 各自开启订阅转换接口和原生转换服务，私用时建议使用各自的凭证模式，避免匿名请求占用下游配额。

A 只需出站访问源站、允许的规则依赖和 B。在后端池添加 B 的 HTTPS 主地址并检测 `native_push`，保持 TLS 证书与主机名校验。无需在 A 安装转换器、开放公网回调、增加 Docker 网络或映射私有端口。与直接使用私有执行器时一样，真实内容抓取、规则、后处理和渲染都由 A 完成，执行端只处理匿名节点，A 验证回执。A 的用户仍须能通过局域网或 VPN 访问 A；不要把 A 的公开页展示地址改为 B。详见[能力矩阵](EXCHANGE.md#内网与公网能力报告)。

**可选默认节点**：仅在 A 确需支持 `insert=true` 时设置 `EXCHANGE_INSERT_FILE`，使用进程可读的本地普通订阅文件路径。Compose 可在 `.env` 指定容器内路径（如 `/data/public-nodes.txt`），默认不启用、不新增卷。建议将该文件放在管理员维护的只读数据子目录或限制为只读，**不要将数据库所在的整个 `/data` 改为只读**。只在启动时读取一次，非空且不超过 1 MiB；更新后重启，变更环境变量后重建容器。所有可用插入功能的用户都能获得这些节点，禁止放私人节点。不能由客户端传路径、加载脚本或通过 URL 指定此文件。

## 5. 升级与回滚

首次升级前备份数据与密钥，确认私有监听端口可用。原订阅转换接口开启时，首次初始化原生转换服务默认为公开；只允许指定网关时，可先在反代限制 `/api/exchange/v2/`，升级后配置凭证模式并检测后端能力再放行。`/__sg/f/` 仅供私有回读，禁止公网反代。详见[迁移与排错](EXCHANGE.md)。

### 5.1 后台一键容器自更新

在后台点击版本号打开「版本信息」弹窗即可检查并触发容器自更新（首次从不包含该能力的旧版本升级，需先按 5.2 手动升级一次）。「有更新」默认以当前容器官方标签通道的远端 manifest `Docker-Content-Digest` 与本地镜像 `RepoDigests`（无本地摘要时用已提交的自更新历史摘要补偿）比对为主判据，同版本重建或重推也能感知；当未运行在容器、无 Docker 访问权限、非官方镜像通道或远端摘要不可用时，自动回退日期版本号比较并在弹窗标明判据来源与回退原因：

- **前提与权限**：仅支持官方镜像 `ghcr.io/geekmus/subgate` 的标签通道（`:latest` 或日期标签）、单副本运行且 `/data` 已持久化挂载。直连本机需要读写挂载 `/var/run/docker.sock`（等同宿主机 root 权限）；如使用受限 `docker-socket-proxy`，最小权限集合为 `CONTAINERS=1`、`IMAGES=1`、`NETWORKS=1`、`DISTRIBUTION=1`、`POST=1`、`ALLOW_START=1`、`ALLOW_STOP=1`、`ALLOW_RESTARTS=1`、`VERSION=1`、`PING=1`（健康检查已改为更新助手通过共享容器网络或 `host` 回环直连 `/healthz`，常规部署保持 `EXEC=0` 即可；仅 `network_mode: none` 回退路径需要 `EXEC=1`），否则会在停旧容器前以 `HTTP 403` 快速失败；**`docker-socket-proxy` / TCP Docker API 仅应绑定受信任内网且不要在 `DOCKER_API_URL` 中嵌入 `user:pass@` 明文凭据**（`tcp://` 按明文 HTTP 通信，如需跨机通信请使用内网隔离或 HTTPS/mTLS；若 URL 含凭据，助手会通过 `/data` 下的 `0600` 临时文件传递并在终态清理，不写入容器环境变量）。未挂载 Docker 时不影响核心订阅转换，可直接按弹窗中的手动命令升级。
- **重建规格与第三方面板兼容**：自更新重建容器时统一采用 `HostConfig.Binds` 风格（清空 `HostConfig.Mounts`，`tmpfs` 保留在 `HostConfig.Tmpfs`），`Config.Image` 保留可拉取镜像标签（创建前二次校验标签指向的镜像 ID 防止并发漂移），并剥离旧镜像的 `org.opencontainers.image.*` 标签以继承新镜像版本元数据。尽管重建结果与 `docker run -v` 同构，仍建议通过后台「一键更新」或 `docker compose` 升级，避免部分第三方面板（如 DPanel）自带「更新镜像」功能重复挂载 `docker.sock` 或错误解析镜像字段。
- **Compose 镜像标签漂移**：单副本 Docker Compose 允许通过二次确认执行一键更新，但该操作只重建运行中的容器，不会自动改写宿主机上的 `docker-compose.yml`。如原 compose 文件固定了旧日期标签，更新后请同步修改文件，或在 `:latest` 通道下使用 `docker compose up -d --pull always`，避免后续 `docker compose up -d` 将版本回退。
- **后台异步执行与进度恢复**：触发更新后，`POST /api/admin/version/self-update/start` 立即返回 `202 Accepted`，后续的标签解析、镜像拉取、摘要校验、在线备份与助手启动全部在服务器后台任务执行。刷新页面或关闭弹窗不会中断更新；重新打开后台后会自动接管轮询并在顶部横幅与「版本信息」弹窗中展示当前阶段与执行步骤日志。
- **在线备份与助手容器**：后台任务在切换前会通过 SQLite `VACUUM INTO` 生成 `/data/self-update-backup-<ts>.db`（失败立即阻断更新），随后使用目标新镜像启动一次性助手容器 `subgate-self-update-helper-<ts>`（`RestartPolicy: on-failure:3`，`AutoRemove: false`，状态持久化在 `/data/self-update.json`）。更新完成且确认稳定后，可按需清理已退出的 helper 容器：
  ```bash
  docker rm $(docker ps -aq --filter "label=subgate.role=self-update-helper" --filter "status=exited")
  ```

### 5.2 手动升级与最坏情况手动恢复

手动升级（推荐先备份 `/data`，含 `subgate.db` 与 `db.key`）：

```bash
docker compose pull && docker compose up -d
# 或确保拉取最新标签并重建：
docker compose up -d --pull always
```

若自动更新失败且旧容器也未能自动恢复（状态停留在 `failed`），系统已保留备份文件与旧容器现场，可按以下顺序手动恢复：

```bash
# 1. 查看当前容器与备份容器（形如 subgate-backup-<ts>）
docker ps -a

# 2. 停止并移除启动失败的新容器（如存在）
docker stop subgate && docker rm subgate

# 3. 恢复数据库备份（清理 -wal/-shm，严禁删除 db.key，建议用 cp 保留备份文件）
rm -f ./data/subgate.db-wal ./data/subgate.db-shm
cp ./data/self-update-backup-<ts>.db ./data/subgate.db

# 4. 将备份容器改回原名并启动
docker rename subgate-backup-<ts> subgate
docker start subgate
```

回滚到指定历史版本也可直接将镜像标签改为具体日期版本（如 `ghcr.io/geekmus/subgate:2026.12.19`）后重建容器。完整演练步骤见 [SELF_UPDATE_DRILL.md](SELF_UPDATE_DRILL.md)，更多运维说明见 [operations.md](operations.md)。
