# 容器自更新真实容器演练清单

本清单用于在发布前或升级运维前，端到端验证 Subgate 容器自更新（P1–P3）在正常与异常路径上的可靠性。每项均标明是否**必须使用真实 Docker 环境**。

> 演练前准备：在测试机备份 `/data`（含 `subgate.db` 与 `db.key`），确认当前运行的旧版本已包含 `self-update` 能力（首次从更早版本升级需先手动 `docker compose pull && docker compose up -d`）。若使用 `docker-socket-proxy` 或 TCP 端点，请仅绑定受信任内网且不要在 `DOCKER_API_URL` 中嵌入 `user:pass@` 明文凭据。

---

## 1. 核心更新与回滚场景（必须真实 Docker）

| # | 场景 | 环境要求 | 操作步骤 | 预期结果 |
| --- | --- | --- | --- | --- |
| 1 | **独立容器成功更新** | `[需真实 Docker]` | 启动官方日期 tag 或 `:latest` 旧版单容器（挂载 `/data` 与 `docker.sock`），在「版本信息」弹窗点「更新容器」并确认 | `POST start` 返回 `202`；依次经过 `inspecting → backing_up → stopping → renaming → pulling → creating → starting → health_checking → committed`；旧容器被清理，新容器保留原端口/环境变量/网络别名与静态 IP，`HostConfig.Binds` 生效且 `HostConfig.Mounts` 为 `null`，`Config.Image` 保持可拉取标签，OCI 版本标签更新为新镜像版本，弹窗自动刷新版本号 |
| 2 | **镜像拉取失败** | `[需真实 Docker]` | 阻断 GHCR 出网或模拟拉取超时后点击更新 | 拉取阶段快速失败并返回错误，**未停止旧容器、未改动数据库**；弹窗展示错误与可复制手动命令 |
| 3 | **创建/代理权限失败（403）** | `[需真实 Docker]` | 接入只读或禁 `POST /containers/create` 的 `docker-socket-proxy` 后触发更新 | 在停旧容器前快速失败（`HTTP 403`）；旧容器保持运行无中断；弹窗提示代理权限不足并展示手动命令 |
| 4 | **新容器健康检查失败回滚** | `[需真实 Docker]` | 使用会启动失败或 `/healthz` 返回非 200 的测试镜像/端口异常触发切换 | 经过 `health_checking → rolling_back → rolled_back`；自动停止并删除新容器、恢复 DB 备份、将备份容器改回原名并重启、验证旧容器双端口 `/healthz` 恢复正常 |
| 5 | **DB 迁移失败后备份恢复** | `[需真实 Docker]` | 更新前在后台新增一条短链/审计记录；模拟新容器写入损坏数据后健康检查失败触发回滚 | 回滚完成后旧容器数据与更新前一致；`-wal`/`-shm` 已清理；`db.key` 未被修改；`/data/self-update-backup-<ts>.db` 备份文件保留未删 |
| 6 | **Docker Compose 单副本更新** | `[需真实 Docker]` | 使用 `docker compose up -d` 启动单副本服务；点击「更新容器」 | 触发**二次确认**（明确提示 `docker-compose.yml` 标签漂移）；更新成功后状态含 `composeMode: true`；弹窗提示事后同步 compose 文件镜像标签或执行 `docker compose up -d --pull always` |
| 7 | **残留任务启动巡检（reconcile）** | `[需真实 Docker]` | 手动构造非终态 `/data/self-update.json` 且对应 helper 容器不存在/已退出，重启 Subgate | 启动巡检自动将状态收敛为 `failed` 并写入说明，避免一直卡在“更新中”阻塞后续操作 |

## 2. 拒绝矩阵与无 Docker 体验

| # | 场景 | 环境要求 | 操作步骤 | 预期结果 |
| --- | --- | --- | --- | --- |
| 8 | **无 Docker socket 环境** | `[需真实 Docker]`（也可用 `[可本地/模拟验证]` 辅助） | 启动不挂载 `/var/run/docker.sock` 且未配 `DOCKER_API_URL` 的容器，打开版本弹窗、托管转换器页、系统自检 | 版本弹窗显示「需手动更新」+ 核心订阅转换不受影响说明 + 紧凑版 `DockerSocketGuide` + 可复制 `compose`/`docker run` 命令；托管转换器页为温和空态（无刺眼红色报错）；系统自检中「托管转换器」为 `Warn`（非 `Skip`） |
| 9 | **Swarm / K8s / 多副本 Compose 拒绝** | `[需真实 Docker]`（规则逻辑已有单测 `[可本地/模拟验证]`） | 在带 `com.docker.swarm.*`、`io.kubernetes.*` 标签或同 Compose 服务 `replicas >= 2` 的环境中打开版本弹窗 | `capability.available = false`，展示对应编排限制原因与手动命令；直接请求 `POST start` 返回 `400` |
| 10 | **`--rm` / 固定 digest / 第三方镜像 / 数据目录未挂载拒绝** | `[需真实 Docker]`（规则逻辑已有单测 `[可本地/模拟验证]`） | 分别用 `--rm`、`@sha256:...`、非 `ghcr.io/geekmus/subgate` 镜像、未挂载 `/data` 启动容器 | 全部拒绝一键更新并给出明确原因与手动命令；`POST start` 返回 `400` |

## 3. 并发、鉴权、断线重连与多端 UI

| # | 场景 | 环境要求 | 操作步骤 | 预期结果 |
| --- | --- | --- | --- | --- |
| 11 | **并发防重入（409）** | `[需真实 Docker]` / `[可本地/模拟验证]` | 更新进行中连续点击按钮或在另一浏览器标签再次调用 `POST /api/admin/version/self-update/start` | 前端更新中按钮禁用；后端返回 `409 Conflict`；前端收到 `409` 后自动接入现有状态轮询 |
| 12 | **401 会话过期停止轮询** | `[可本地/模拟验证]` | 轮询期间清除 `sg_session` Cookie 或模拟接口返回 `401` | 立即停止轮询（不再发请求），展示重新登录提示，未登录直接请求 `capability`/`status`/`start` 均返回 `401` |
| 13 | **断网 / 502 / 503 / 504 指数退避重连** | `[需真实 Docker]`（也可用 DevTools `[可本地/模拟验证]`） | 容器切换重启期间观察网络面板，或用 DevTools 模拟断网与 `502`/`503`/`504` | 面板显示温和提示「页面可能短暂断开，正在等待新容器启动…」且**不显示红色报错**；轮询间隔按指数退避（1.5s → 上限 5s）；恢复后自动展示 `committed`/`rolled_back`/`failed` 终态 |
| 14 | **桌面端 & 移动端 + 亮/暗主题** | `[可本地/模拟验证]` | 在桌面宽屏与 `≤639px` 手机视口下切换亮/暗色主题，检查版本弹窗、步骤时间线、确认弹窗与手动命令复制 | 单列布局不溢出、不横向裁切，按钮触控高度正常，无刺眼配色或可读性问题 |

## 4. 演练后检查与清理（真实 Docker）

```bash
# 1. 核对重建后容器的镜像标签、Binds/Mounts 与 OCI 版本标签
docker inspect subgate --format '{{.Config.Image}} | {{json .HostConfig.Binds}} | {{json .HostConfig.Mounts}} | {{index .Config.Labels "org.opencontainers.image.version"}}'

# 2. 检查是否存在已退出的一次性更新助手容器
docker ps -a --filter "label=subgate.role=self-update-helper"

# 3. 确认更新稳定后，可清理已退出的 helper 容器
docker rm $(docker ps -aq --filter "label=subgate.role=self-update-helper" --filter "status=exited")

# 4. 确认数据目录状态与备份文件（db.key 严禁删除）
ls -lh ./data/subgate.db ./data/db.key ./data/self-update.json ./data/self-update-backup-*.db
```
