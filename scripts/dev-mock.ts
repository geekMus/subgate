// 本地 UI 联调：不启动 Rust 后端与 Docker，用固定 mock 数据启动后台 API + Vite（27102）。
// Vite 的 /api 代理固定指向 http://127.0.0.1:27101，因此 mock API 监听该端口；
// 打开 http://127.0.0.1:27102/admin/#converters 即可查看托管转换器页面。
import { createServer } from "vite";

const API_PORT = 27101;
const WEB_PORT = 27102;
let mockSelfUpdateStartedAt: number | null = null;
let mockSelfUpdateRunId: string | null = null;

type MockInstance = {
  id: number;
  name: string;
  driver: string;
  status: string;
  containerId: string;
  containerName: string;
  image: string;
  imageId: string;
  currentDigest: string;
  previousImage: string;
  previousDigest: string;
  port: number;
  dockerConfig: {
    network: string;
    ipAddress: string;
    mounts: { source: string; target: string; readOnly: boolean }[];
    ports: { hostIp: string; hostPort: number | null; containerPort: number; protocol: string }[];
    dns: string[];
    extraHosts: { host: string; ip: string }[];
    restartPolicy: string;
  };
  url: string;
  backendId: number | null;
  autoUpdate: boolean;
  updateIntervalSec: number;
  lastCheckedAt: number | null;
  lastUpdateAt: number | null;
  lastError: string;
  message: string;
  envKeys: string[];
  hasPreviousVersion: boolean;
  createdAt: number;
  updatedAt: number;
};

const MINUTE = 60 * 1000;
const seed = Date.now();
const REMOTE_DIGEST: Record<number, string> = {
  1: "sha256:6c1f0a2d94b73f5e8ac1d0f2b7e41c9a53d8e7f0b1c2d3e4f5a6b7c8d9e0f1a2b",
  2: "sha256:1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f801",
  3: "sha256:abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
};

function dockerConfig(port: number) {
  return {
    network: "subgate-net",
    ipAddress: "",
    mounts: [{ source: "/srv/subgate/converters", target: "/config", readOnly: false }],
    ports: [{ hostIp: "0.0.0.0", hostPort: port, containerPort: port, protocol: "tcp" }],
    dns: [],
    extraHosts: [],
    restartPolicy: "unless-stopped",
  };
}

const instances: MockInstance[] = [
  {
    id: 1,
    name: "clash-main",
    driver: "docker",
    status: "running",
    containerId: "9f2c7be41d8a",
    containerName: "subgate-converter-clash-main",
    image: "ghcr.io/tindy2013/subconverter:latest",
    imageId: "sha256:2b6b0e8f0d3f2f6d8a1c",
    currentDigest: "sha256:0d6f7c5a4b3e2d1c0f9e8d7c6b5a4938271605f4e3d2c1b0a9f8e7d6c5b4a39",
    previousImage: "ghcr.io/tindy2013/subconverter:0.9.0",
    previousDigest: "sha256:9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b",
    port: 25500,
    dockerConfig: dockerConfig(25500),
    url: "http://192.168.31.200:25500",
    backendId: 3,
    autoUpdate: true,
    updateIntervalSec: 3600,
    lastCheckedAt: seed - 4 * MINUTE,
    lastUpdateAt: seed - 26 * 60 * MINUTE,
    lastError: "",
    message: "运行中",
    envKeys: ["SUB_CONVERTER_PORT", "TZ"],
    hasPreviousVersion: true,
    createdAt: seed - 9 * 24 * 60 * MINUTE,
    updatedAt: seed - 4 * MINUTE,
  },
  {
    id: 2,
    name: "surge-relay",
    driver: "docker",
    status: "running",
    containerId: "5c8d1a2f9b04",
    containerName: "subgate-converter-surge-relay",
    image: "ghcr.io/tindy2013/subconverter:0.9.0",
    imageId: "sha256:71d4a9c3e8b2",
    currentDigest: REMOTE_DIGEST[2],
    previousImage: "",
    previousDigest: "",
    port: 25501,
    dockerConfig: dockerConfig(25501),
    url: "http://192.168.31.200:25501",
    backendId: 4,
    autoUpdate: false,
    updateIntervalSec: 3600,
    lastCheckedAt: seed - 2 * 60 * MINUTE,
    lastUpdateAt: seed - 12 * 24 * 60 * MINUTE,
    lastError: "",
    message: "运行中",
    envKeys: ["TZ"],
    hasPreviousVersion: false,
    createdAt: seed - 12 * 24 * 60 * MINUTE,
    updatedAt: seed - 2 * 60 * MINUTE,
  },
  {
    id: 3,
    name: "lab-backup",
    driver: "docker",
    status: "stopped",
    containerId: "b41e7d0c9a25",
    containerName: "subgate-converter-lab-backup",
    image: "ghcr.io/tindy2013/subconverter:latest",
    imageId: "sha256:3f8e2a6c1d90",
    currentDigest: REMOTE_DIGEST[3],
    previousImage: "",
    previousDigest: "",
    port: 25502,
    dockerConfig: dockerConfig(25502),
    url: "http://192.168.31.200:25502",
    backendId: null,
    autoUpdate: false,
    updateIntervalSec: 7200,
    lastCheckedAt: seed - 26 * 60 * MINUTE,
    lastUpdateAt: null,
    lastError: "",
    message: "已停止",
    envKeys: [],
    hasPreviousVersion: false,
    createdAt: seed - 30 * 24 * 60 * MINUTE,
    updatedAt: seed - 26 * 60 * MINUTE,
  },
];

type MockTask = {
  id: number;
  action: string;
  instanceId: number | null;
  instanceName: string;
  status: string;
  stage: string;
  stageLabel: string;
  message: string;
  error: string | null;
  createdAt: number;
  startedAt: number | null;
  finishedAt: number | null;
  logCount: number;
};

const tasks: MockTask[] = [
  {
    id: 900,
    action: "check-update",
    instanceId: 2,
    instanceName: "surge-relay",
    status: "success",
    stage: "done",
    stageLabel: "已完成",
    message: "实例「surge-relay」已是最新版本",
    error: null,
    createdAt: seed - 6 * MINUTE,
    startedAt: seed - 6 * MINUTE,
    finishedAt: seed - 6 * MINUTE + 4200,
    logCount: 3,
  },
];
let taskSeq = 1000;

const TASK_LABELS: Record<string, { stage: string; label: string; message: string }> = {
  update: { stage: "pull", label: "拉取镜像", message: "正在拉取最新镜像并重建容器" },
  uninstall: { stage: "remove", label: "移除容器", message: "正在停止并移除容器实例" },
  start: { stage: "start", label: "启动容器", message: "正在启动容器实例" },
  stop: { stage: "stop", label: "停止容器", message: "正在停止容器实例" },
  restart: { stage: "restart", label: "重启容器", message: "正在重启容器实例" },
  rollback: { stage: "rollback", label: "回滚镜像", message: "正在回滚到上一个版本" },
};

function shortDigest(value: string) {
  return value.replace(/^sha256:/, "").slice(0, 12);
}

function startTask(action: string, inst: MockInstance) {
  const meta = TASK_LABELS[action] ?? TASK_LABELS.update;
  const task: MockTask = {
    id: ++taskSeq,
    action,
    instanceId: inst.id,
    instanceName: inst.name,
    status: "running",
    stage: meta.stage,
    stageLabel: meta.label,
    message: meta.message,
    error: null,
    createdAt: Date.now(),
    startedAt: Date.now(),
    finishedAt: null,
    logCount: 2,
  };
  tasks.unshift(task);
  const delay = action === "uninstall" ? 2600 : 4200;
  setTimeout(() => {
    task.status = "success";
    task.stage = "done";
    task.stageLabel = "已完成";
    task.finishedAt = Date.now();
    if (action === "update") {
      const previous = inst.currentDigest;
      inst.previousDigest = previous;
      inst.hasPreviousVersion = true;
      inst.currentDigest = REMOTE_DIGEST[inst.id];
      inst.lastUpdateAt = Date.now();
      inst.lastCheckedAt = Date.now();
      inst.message = `已更新到 ${shortDigest(inst.currentDigest)}`;
      task.message = `实例「${inst.name}」已更新到 ${shortDigest(inst.currentDigest)}`;
    } else if (action === "uninstall") {
      const index = instances.findIndex((item) => item.id === inst.id);
      if (index >= 0) instances.splice(index, 1);
      task.message = `实例「${inst.name}」已卸载`;
    } else if (action === "stop") {
      inst.status = "stopped";
      inst.message = "已停止";
      task.message = `实例「${inst.name}」已停止`;
    } else if (action === "start") {
      inst.status = "running";
      inst.message = "运行中";
      task.message = `实例「${inst.name}」已启动`;
    } else {
      inst.status = "running";
      task.message = `实例「${inst.name}」操作已完成`;
    }
    inst.updatedAt = Date.now();
  }, delay);
  return task;
}

function json(data: unknown, status = 200) {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "content-type": "application/json; charset=utf-8" },
  });
}

function converterList() {
  return {
    items: instances,
    settings: {
      dockerApiUrl: "unix:///var/run/docker.sock",
      dockerNetwork: "subgate-net",
      dockerConfigured: true,
      dockerApiUrlSource: "detected",
      detectedDockerApiUrl: "unix:///var/run/docker.sock",
    },
    catalog: [
      {
        id: "subconverter",
        name: "subconverter",
        description: "订阅转换后端",
        driver: "docker",
        engine: "subconverter",
        protocol: "http",
        image: "ghcr.io/tindy2013/subconverter:latest",
        defaultPort: 25500,
        containerPort: 25500,
        healthPath: "/version",
        multiInstance: true,
        requiresImage: true,
        docsUrl: "https://github.com/tindy2013/subconverter",
        tags: ["clash", "surge"],
      },
    ],
  };
}

function matches(pathname: string) {
  return pathname.match(/^\/api\/admin\/converters\/(\d+)(?:\/[a-z-]+)?$/);
}

const server = Bun.serve({
  hostname: "127.0.0.1",
  port: API_PORT,
  idleTimeout: 30,
  async fetch(request) {
    const url = new URL(request.url);
    const pathname = url.pathname;
    const method = request.method.toUpperCase();
    await Bun.sleep(80);

    if (pathname === "/api/admin/me") {
      return json({
        authenticated: true,
        authRequired: false,
        usingDefaultPassword: false,
        expiresAt: null,
        version: "v2026.12.27.1",
        brandName: "Subgate",
      });
    }
    if (pathname === "/api/admin/login" && method === "POST") {
      return json({ authenticated: true, authRequired: false, expiresAt: null, version: "v2026.12.27.1" });
    }
    if (pathname === "/api/admin/project-rules") {
      return json({
        enabled: true,
        source: "auto",
        includeTest: true,
        ttlSecs: 1800,
        applied: [["cm-online-full-cf", "stable"]],
        testMatchesStable: false,
        channels: [
          {
            channel: "stable",
            branch: "main",
            fetchedAt: Date.now(),
            error: null,
            stale: false,
            items: [
              {
                id: "cm-online-full-cf",
                label: "基于 CM_Online_Full_CF 动态增强规则",
                description: "CM_Online_Full_CF（ACL4SSR Online Full CF）静态基座加网关动态调整的预设规则",
                file: "presets/cm-online-full-cf/routing.ini",
                sha256: "ad0357e67855234eafafe30e3afe693b34ba22879709cc65179b99a835789d3d",
                kind: "full",
                tags: [{ text: "推荐", color: "#2563eb" }],
              },
            ],
          },
          {
            channel: "test",
            branch: "dev",
            fetchedAt: Date.now() - 120000,
            error: null,
            stale: false,
            items: [
              {
                id: "cm-online-full-cf",
                label: "基于 CM_Online_Full_CF 动态增强规则",
                description: "CM_Online_Full_CF（ACL4SSR Online Full CF）静态基座加网关动态调整的预设规则",
                file: "presets/cm-online-full-cf/routing.ini",
                sha256: "9f2c11aa77b0c4d73e5f8a0b1c2d3e4f5061728394a5b6c7d8e9f0011223344",
                kind: "full",
                tags: [{ text: "测试", color: "#d97706" }],
              },
            ],
          },
        ],
      });
    }
    if (pathname === "/api/admin/project-rules/refresh") {
      return json({ ok: true });
    }
    if (
      pathname === "/api/admin/project-rules/apply" ||
      pathname === "/api/admin/project-rules/remove"
    ) {
      return json({ url: "/__sg/rules/cm-online-full-cf.ini", added: true, removed: true });
    }
    if (pathname === "/api/admin/stats") {
      return json({
        windowHours: 24,
        totalRequests: 0,
        todayRequests: 0,
        blockedRequests: 0,
        ratelimitedRequests: 0,
        errorRequests: 0,
        uniqueIps: 0,
        activeBlacklistRules: 0,
        avgLatencyMs: 0,
        failoverRequests: 0,
        cacheHits: 0,
        timeline: [],
        topDomains: [],
        topSubIds: [],
        topIps: [],
      });
    }
    if (pathname === "/api/admin/version/self-update/start" && method === "POST") {
      mockSelfUpdateStartedAt = Date.now();
      mockSelfUpdateRunId = `mock-run-${mockSelfUpdateStartedAt}`;
      return json(
        {
          phase: "preparing",
          runId: mockSelfUpdateRunId,
          startedAt: mockSelfUpdateStartedAt,
          updatedAt: mockSelfUpdateStartedAt,
          targetImage: "ghcr.io/geekmus/subgate:latest",
          steps: [
            {
              at: mockSelfUpdateStartedAt,
              phase: "preparing",
              message: "已接收更新请求，正在后台准备目标镜像与更新环境",
            },
          ],
        },
        202,
      );
    }
    if (pathname === "/api/admin/version/self-update/status") {
      if (!mockSelfUpdateStartedAt) {
        return json({ phase: "idle", steps: [] });
      }
      const elapsed = Date.now() - mockSelfUpdateStartedAt;
      const timeline = [
        { at: 0, phase: "preparing", message: "已接收更新请求，正在后台准备目标镜像与更新环境" },
        { at: 1500, phase: "pulling", message: "正在拉取目标镜像 ghcr.io/geekmus/subgate:latest" },
        { at: 4000, phase: "backing_up", message: "正在在线备份数据库" },
        { at: 5500, phase: "inspecting", message: "已完成镜像拉取与数据库备份，正在交由更新助手切换容器" },
        { at: 7000, phase: "stopping", message: "正在停止旧容器 subgate" },
        { at: 8500, phase: "creating", message: "正在创建新容器 subgate" },
        { at: 10000, phase: "health_checking", message: "正在验证新容器公网与管理端口健康状态" },
        { at: 12000, phase: "committed", message: "新容器已就绪并完成更新" },
      ];
      const steps = timeline
        .filter((item) => elapsed >= item.at)
        .map((item) => ({
          at: mockSelfUpdateStartedAt! + item.at,
          phase: item.phase,
          message: item.message,
        }));
      const current = steps[steps.length - 1] ?? timeline[0]!;
      return json({
        phase: current.phase,
        runId: mockSelfUpdateRunId,
        startedAt: mockSelfUpdateStartedAt,
        updatedAt: current.at,
        targetImage: "ghcr.io/geekmus/subgate:latest",
        steps,
      });
    }
    if (pathname === "/api/admin/version/notes") {
      const mode = url.searchParams.get("mode") || "pending";
      const from = url.searchParams.get("from") || "2027.01.01";
      const to = url.searchParams.get("to") || "2027.01.02";
      const releases = [
        {
          version: "2027.01.02",
          title: "v2027.01.02",
          notes: "## ✨ 新功能\n### 更新与运维\n- 容器更新改为后台异步执行，刷新页面可继续查看进度与日志\n\n## 🐛 问题修复\n### 规则管理\n- 修复真实服务器 IP 自动分组超时与 Fake-IP 回退问题",
          url: "https://github.com/geekMus/subgate/releases/tag/2027.01.02",
          publishedAt: "2027-01-02T04:00:00Z",
          pending: mode !== "since_last",
          hasBreaking: false,
        },
        {
          version: "2027.01.01.1",
          title: "v2027.01.01.1",
          notes: "## ⚡ 性能改进\n### 更新与运维\n- 优化镜像摘要检查与更新说明缓存",
          url: "https://github.com/geekMus/subgate/releases/tag/2027.01.01.1",
          publishedAt: "2027-01-01T12:00:00Z",
          pending: mode !== "since_last",
          hasBreaking: false,
        },
      ];
      return json({
        ok: true,
        current: "2027.01.01",
        latest: "2027.01.02",
        fromVersion: from,
        toVersion: to,
        total: releases.length,
        releases,
        cachedAt: Date.now(),
        stale: false,
        error: null,
      });
    }
    if (pathname === "/api/admin/version/self-update/capability") {
      return json({
        available: true,
        reason: "当前容器满足自动更新条件，支持拉取新镜像并在失败时自动回滚",
        mode: "standalone",
        dockerConnected: true,
        inContainer: true,
        containerId: "mock-container",
        containerName: "subgate",
        currentImage: "ghcr.io/geekmus/subgate:latest",
        currentVersion: "2027.01.01",
        targetVersion: "2027.01.02",
        targetImage: "ghcr.io/geekmus/subgate:latest",
        composeProject: null,
        multiReplica: false,
        dataMounted: true,
        dataWritable: true,
        hostnameNote: "",
        manualCommands: { compose: "docker compose pull && docker compose up -d", dockerRun: "docker pull x" },
      });
    }
    if (pathname === "/api/admin/version/check") {
      const updateAvailable = !url.searchParams.get("uptodate");
      return json({
        ok: true,
        current: "2027.01.01",
        latest: updateAvailable ? "2027.01.02" : "2027.01.01",
        updateAvailable,
        checkBasis: "tag",
        pendingReleaseCount: updateAvailable ? 2 : 0,
        hasBreakingChanges: false,
        checkedAt: Date.now(),
        repoUrl: "https://github.com/geekMus/subgate",
        image: "ghcr.io/geekmus/subgate",
        imageUrl: "https://github.com/geekMus/subgate/pkgs/container/subgate",
        source: "mock",
        error: null,
      });
    }
    if (pathname === "/api/admin/backends") {
      return json({
        items: [],
        summary: { total: 0, enabled: 0, healthy: 0, openCircuit: 0, draining: 0, activeRequests: 0, strategy: "weighted_rr" },
        routing: {
          strategy: "weighted_rr",
          maxAttempts: 3,
          attemptTimeoutMs: 5000,
          totalTimeoutMs: 15000,
          probeIntervalSec: 60,
          failureThreshold: 3,
          cooldownSec: 60,
          stickyKey: "sub_id",
          canaryBackendId: null,
          canaryPercent: 0,
          cacheEnabled: false,
          cacheTtlSec: 60,
          cacheMaxEntries: 128,
          cacheMaxBodyBytes: 1048576,
          cacheStaleIfError: false,
        },
      });
    }
    if (pathname === "/api/admin/cache") {
      return json({
        enabled: false,
        entries: 0,
        maxEntries: 0,
        hits: 0,
        misses: 0,
        coalesced: 0,
        staleHits: 0,
        evictions: 0,
      });
    }
    if (pathname === "/api/admin/converters/catalog") {
      return json({
        engines: converterList().catalog,
        drivers: ["docker"],
        defaults: { dockerApiUrl: "unix:///var/run/docker.sock", dockerNetwork: "subgate-net" },
        warnings: [],
      });
    }
    if (pathname === "/api/admin/converters" && method === "GET") {
      return json(converterList());
    }
    if (pathname === "/api/admin/converters/tasks" && method === "GET") {
      return json({
        tasks,
        activeCount: tasks.filter((task) => task.status === "running" || task.status === "queued").length,
      });
    }
    if (pathname.startsWith("/api/admin/converters/tasks/") && method === "GET") {
      const id = Number(pathname.split("/").pop());
      const task = tasks.find((item) => item.id === id) ?? tasks[0];
      return json({
        task: {
          ...task,
          logs: [
            { at: task.createdAt, level: "info", text: "（mock）开始处理任务" },
            { at: task.createdAt + 300, level: "success", text: task.message },
          ],
        },
      });
    }
    if (pathname === "/api/admin/converters/docker/networks") {
      return json({
        ok: true,
        networks: ["bridge", "host", "subgate-net"],
        details: [
          { name: "bridge", driver: "bridge", subnet: "172.17.0.0/16", gateway: "172.17.0.1", usedIps: [], supportsStaticIp: true },
          { name: "subgate-net", driver: "bridge", subnet: "172.20.0.0/16", gateway: "172.20.0.1", usedIps: [], supportsStaticIp: true },
        ],
        resolvedNetwork: "subgate-net",
      });
    }
    if (pathname === "/api/admin/backends/weight-suggestions") {
      return json({
        generatedAt: Date.now(),
        items: [
          {
            backendId: 3,
            name: "clash-main",
            currentWeight: 100,
            suggestedWeight: 100,
            requests: 12840,
            successes: 12789,
            failures: 51,
            successRate: 0.996,
            ewmaLatencyMs: 184,
            circuit: "closed",
            online: true,
            enabled: true,
            drain: false,
            rationale: "（mock）成功率与延迟稳定",
          },
          {
            backendId: 4,
            name: "surge-relay",
            currentWeight: 80,
            suggestedWeight: 80,
            requests: 6420,
            successes: 6371,
            failures: 49,
            successRate: 0.992,
            ewmaLatencyMs: 236,
            circuit: "closed",
            online: true,
            enabled: true,
            drain: false,
            rationale: "（mock）延迟略高",
          },
        ],
        notes: ["（mock）权重建议仅用于界面演示"],
      });
    }

    const match = matches(pathname);
    if (match) {
      const id = Number(match[1]);
      const inst = instances.find((item) => item.id === id);
      if (!inst) return json({ error: "实例不存在（mock）" }, 404);
      if (pathname.endsWith("/check-update")) {
        await Bun.sleep(650);
        const latest = REMOTE_DIGEST[id] ?? inst.currentDigest;
        const available = inst.currentDigest !== latest;
        inst.lastCheckedAt = Date.now();
        return json({
          updateAvailable: available,
          current: inst.currentDigest,
          latest,
          instance: inst,
        });
      }
      if (pathname.endsWith("/update")) {
        return json({ ok: true, async: true, task: startTask("update", inst) });
      }
      if (pathname.endsWith("/start")) {
        return json({ ok: true, async: true, task: startTask("start", inst) });
      }
      if (pathname.endsWith("/stop")) {
        return json({ ok: true, async: true, task: startTask("stop", inst) });
      }
      if (pathname.endsWith("/restart")) {
        return json({ ok: true, async: true, task: startTask("restart", inst) });
      }
      if (pathname.endsWith("/rollback")) {
        return json({ ok: true, async: true, task: startTask("rollback", inst) });
      }
      if (pathname.endsWith("/logs")) {
        return json({ logs: "[mock] subconverter ready\n[mock] listening on 0.0.0.0:25500" });
      }
      if (method === "PATCH") {
        const body = (await request.json().catch(() => ({}))) as { autoUpdate?: boolean; updateIntervalSec?: number };
        if (typeof body.autoUpdate === "boolean") inst.autoUpdate = body.autoUpdate;
        if (typeof body.updateIntervalSec === "number") inst.updateIntervalSec = body.updateIntervalSec;
        return json({ ok: true, instance: inst });
      }
      if (method === "DELETE") {
        return json({ ok: true, async: true, task: startTask("uninstall", inst) });
      }
      if (method === "GET") return json({ instance: inst });
      return json({ ok: true, instance: inst });
    }
    if (pathname === "/api/admin/converters" && method === "POST") {
      return json({ error: "mock 环境不实际安装实例" }, 400);
    }
    if (pathname === "/api/admin/converters/auto-update/run") {
      return json({ ok: true, results: [] });
    }
    if (pathname.startsWith("/api/admin/")) {
      return method === "GET" ? json({}) : json({ ok: true });
    }
    return json({ error: "not found" }, 404);
  },
});

console.log(`[mock] API listening on http://127.0.0.1:${server.port} (data: 3 mock instances)`);

const vite = await createServer({ configFile: "vite.config.ts" });
await vite.listen();
vite.printUrls();
console.log(`[mock] 打开 http://127.0.0.1:${WEB_PORT}/admin/#converters 查看托管转换器（mock 数据）`);

let closing = false;
async function shutdown() {
  if (closing) return;
  closing = true;
  try {
    await vite.close();
  } catch {
    // ignore
  }
  server.stop(true);
  process.exit(0);
}
process.on("SIGINT", () => void shutdown());
process.on("SIGTERM", () => void shutdown());
