# 文档索引

## 使用与部署

| 文档 | 一句话定位 | 适用读者 |
| --- | --- | --- |
| [../README.md](../README.md)（[English](../README_EN.md)） | Subgate 项目简介、核心能力全景与快速开始 | 所有用户、首次评估者 |
| [DEPLOY.md](./DEPLOY.md) | 生产部署（Docker Compose / `docker run`）、反代边界、容器自更新与手动回滚 | 自托管部署者、运维 |
| [GUIDE.md](./GUIDE.md) | 端口与端点、环境变量、后台功能、管理 API、监控指标与数据备份 | 管理员、日常运维 |
| [EXCHANGE.md](./EXCHANGE.md)（[English](./EXCHANGE.md#english)） | 私有回读、原生转换 v1、凭证迁移、接口限制与故障排查 | 网关管理员、接口调用方 |
| [RULE_ENGINE.md](./RULE_ENGINE.md) | 规则分层模型、静态删组与 Clash/Mihomo 动态策略后处理 | 规则编排者、进阶用户 |
| [operations.md](./operations.md) | 日期版本（`YYYY.MM.DD[.N]`）、四架构镜像发布、托管转换器与 CI/CD 规则 | 发布维护者、运维 |
| [SELF_UPDATE_DRILL.md](./SELF_UPDATE_DRILL.md) | 容器自更新真实 Docker 演练清单（更新、回滚、断连与拒绝矩阵） | 发布维护者、升级演练者 |

## 开发与协作

| 文档 | 一句话定位 | 适用读者 |
| --- | --- | --- |
| [development.md](./development.md) | 本地开发环境、校验闸门、前端约定与代码目录结构 | 贡献者、开发者 |
| [../AGENTS.md](../AGENTS.md) | 分支、提交、界面验收与工作流硬性规则 | 维护者、协作 Agent |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | 贡献流程、提交规范与 PR 检查清单 | 开源贡献者 |
| [../SECURITY.md](../SECURITY.md) | 安全边界说明与漏洞报告方式 | 安全研究者、运维 |

## 配置与附加文件

- [.env.example](../.env.example)：环境变量完整示例与默认值说明
- [docker-compose.yml](../docker-compose.yml) / [docker-compose.managed.yml](../docker-compose.managed.yml)：基础部署与 `docker-socket-proxy` 权限加固层
- [rules/README.md](../rules/README.md) / [catalog.json](../rules/catalog.json) / [cm-acl-rule-configs.json](../rules/cm-acl-rule-configs.json)：项目规则目录清单与可选导入的 CM / ACL 静态规则包
- [LICENSE](../LICENSE) / [NOTICE](../NOTICE)：MIT 许可证与第三方归属说明
