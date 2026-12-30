<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { BackendListResponse, BackendView, DashboardStats } from "@shared/types";
import { Activity, Gauge, Globe, RefreshCw, Server, ShieldBan, Users } from "lucide-vue-next";
import { computed, watch } from "vue";
import { branding } from "../branding";
import { formatLatencyMs, formatTimeWindow, routingStrategyLabel } from "../format";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import TimelineChart from "./TimelineChart.vue";
import UiButton from "./ui/UiButton.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = defineProps<{
  stats: DashboardStats | null;
  pool: BackendListResponse | null;
  loading: boolean;
  hours?: number;
}>();

const emit = defineEmits<{
  refresh: [];
  changeHours: [hours: number];
  jumpToLogs: [filter: { ip?: string; domain?: string; subId?: string; target?: string }];
  quickBan: [payload: { type: "ip" | "domain" | "sub_id"; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
  manageBackends: [];
  manageConverters: [];
}>();

function handleRankClick(group: { key: string; filter: (value: string) => { ip?: string; domain?: string; subId?: string; target?: string } }, value: string) {
  emit("jumpToLogs", group.filter(value));
}

watch(
  () => (props.stats?.topIps ?? []).map((item) => item.value).join(","),
  () => {
    const ips = (props.stats?.topIps ?? []).map((item) => item.value);
    if (ips.length > 0) void ensureIpGeo(ips);
  },
  { immediate: true },
);

const OVERVIEW_RANGE_OPTIONS = computed(() => [
  { value: "24", label: t("admin.last24Hours") },
  { value: "168", label: t("admin.last7Days") },
]);
const hoursValue = computed({
  get: () => String(props.hours ?? 24),
  set: (value: string) => emit("changeHours", Number(value)),
});

const poolBackends = computed(() => props.pool?.items ?? []);
const poolStrategy = computed(() => routingStrategyLabel(props.pool?.routing.strategy));
const rangeLabel = computed(() => formatTimeWindow(props.stats?.windowHours ?? props.hours ?? 24));

function backendState(b: BackendView): { label: string; className: string } {
  if (!b.enabled) return { label: t("common.disabled"), className: "" };
  if (b.drain) return { label: t("admin.drainingPaused"), className: "st-pill--warn" };
  if (b.circuit === "open") return { label: t("admin.autoPaused"), className: "st-pill--danger" };
  if (b.circuit === "half_open") return { label: t("admin.attemptingRecovery"), className: "st-pill--warn" };
  if (!b.online) return { label: t("admin.offline"), className: "st-pill--danger" };
  return { label: t("admin.online"), className: "st-pill--ok" };
}

const cards = computed(() => {
  const s = props.stats;
  return [
    {
      label: t("overview.requestsToday"),
      icon: Activity,
      tone: "blue",
      value: s ? s.todayRequests.toLocaleString() : "—",
      sub: s
        ? t("overview.rangeTotalRequestsCacheHitsCache", {
            range: rangeLabel.value,
            total: s.totalRequests.toLocaleString(localeTag()),
            cacheHits: s.cacheHits.toLocaleString(localeTag()),
          })
        : t("overview.waitingData"),
    },
    {
      label: t("overview.blocked"),
      icon: ShieldBan,
      tone: "rose",
      value: s ? (s.blockedRequests + s.ratelimitedRequests).toLocaleString() : "—",
      sub: s
        ? t("overview.blacklistBlockedRateLimitedLimited", {
            blocked: s.blockedRequests.toLocaleString(localeTag()),
            limited: s.ratelimitedRequests.toLocaleString(localeTag()),
          })
        : t("overview.waitingData"),
    },
    {
      label: t("overview.activeIps"),
      icon: Users,
      tone: "cyan",
      value: s ? s.uniqueIps.toLocaleString() : "—",
      sub: s ? t("overview.rangeUniqueClients", { range: rangeLabel.value }) : t("overview.waitingData"),
    },
    {
      label: t("admin.avgLatency"),
      icon: Gauge,
      tone: "amber",
      value: s ? `${s.avgLatencyMs} ms` : "—",
      sub: s
        ? t("overview.backendErrorsErrorsFailoversFailovers", {
            errors: s.errorRequests.toLocaleString(localeTag()),
            failovers: s.failoverRequests.toLocaleString(localeTag()),
          })
        : t("overview.waitingData"),
    },
  ];
});

const rankingGroups = computed(() => {
  const s = props.stats;
  return [
    {
      key: "ips",
      title: t("overview.topClientIps"),
      icon: Users,
      tone: "cyan",
      empty: t("overview.noClientAccessRecords"),
      items: (s?.topIps ?? []).slice(0, 5),
      banType: "ip" as const,
      banReason: `${t("overview.overviewTopClientIp")} · ${rangeLabel.value}`,
      banTitle: t("overview.addClientIpBlacklist"),
      filter: (value: string) => ({ ip: value }),
    },
    {
      key: "subids",
      title: t("overview.topSubscriptionIds"),
      icon: Activity,
      tone: "violet",
      empty: t("overview.noSubscriptionIdsRecognized"),
      items: (s?.topSubIds ?? []).slice(0, 5),
      banType: "sub_id" as const,
      banReason: `${t("overview.overviewTopSubscriptionId")} · ${rangeLabel.value}`,
      banTitle: t("admin.addSubscriptionIdBlacklist"),
      filter: (value: string) => ({ subId: value }),
    },
    {
      key: "domains",
      title: t("overview.topSubscriptionDomains"),
      icon: Globe,
      tone: "amber",
      empty: t("overview.noSubscriptionDomains"),
      items: (s?.topDomains ?? []).slice(0, 5),
      banType: "domain" as const,
      banReason: `${t("overview.overviewTopDomain")} · ${rangeLabel.value}`,
      banTitle: t("overview.addDomainBlacklist"),
      filter: (value: string) => ({ domain: value }),
    },
  ];
});

</script>

<template>
  <div class="st-page st-overview st-page--fill">
    <section class="st-metric-grid" :aria-label="t('overview.overviewMetrics')">
      <article
        v-for="card in cards"
        :key="card.label"
        class="st-card st-metric-card"
        :class="`st-metric-card--${card.tone}`"
      >
        <div class="st-metric-head">
          <span class="st-metric-icon">
            <component :is="card.icon" class="h-4 w-4" />
          </span>
          <span class="st-metric-label">{{ card.label }}</span>
        </div>
        <p class="st-metric-value">{{ card.value }}</p>
        <p class="st-metric-meta" :title="card.sub">{{ card.sub }}</p>
      </article>
    </section>

    <div class="st-overview-grid">
      <section class="st-card st-overview-card st-overview-trend st-zone-card st-zone-card--blue">
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--blue"><Activity class="h-3.5 w-3.5" /></span>
            <h2 class="st-card-title">{{ t("overview.requestsBlocksTrend") }}</h2>
          </div>
          <div class="st-card-head-actions">
            <div class="w-[140px] shrink-0">
              <UiSelect v-model="hoursValue" :options="OVERVIEW_RANGE_OPTIONS" :aria-label="t('overview.overviewTimeRange')" />
            </div>
            <div class="st-chart-legend">
              <span><i style="background: var(--st-chart-1)" />{{ t("admin.allowed") }}</span>
              <span><i style="background: var(--st-danger)" />{{ t("common.blocked") }}</span>
              <span><i style="background: var(--st-warn)" />{{ t("admin.error") }}</span>
            </div>
            <UiButton
              variant="quiet"
              size="sm"
              :title="t('admin.refreshData')"
              :aria-label="t('admin.refreshData')"
              :disabled="loading"
              @click="emit('refresh')"
            >
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
              <span>{{ t("admin.refresh") }}</span>
            </UiButton>
          </div>
        </header>
        <div v-if="stats" class="st-overview-chart">
          <TimelineChart :data="stats.timeline" />
        </div>
        <div v-else class="flex min-h-[260px] flex-1 items-center justify-center">
          <el-skeleton :rows="4" animated class="w-full" />
        </div>
      </section>

      <section class="st-card st-overview-card st-overview-backend st-zone-card st-zone-card--teal">
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h2 class="st-card-title">{{ t("admin.backendPool") }}</h2>
              <p class="st-card-meta">{{ t("overview.strategyUpCountAttempts", { strategy: poolStrategy, count: pool?.routing.maxAttempts ?? 2 }) }}</p>
            </div>
          </div>
          <div class="st-card-head-actions">
            <el-tag
              class="st-pill st-pill--dot"
              :class="
                !pool || pool.summary.enabled === 0
                  ? ''
                  : pool.summary.healthy > 0
                    ? 'st-pill--ok'
                    : 'st-pill--danger'
              "
            >
              {{
                !pool
                  ? t("admin.checking")
                  : pool.summary.enabled === 0
                    ? t("admin.notEnabled")
                    : t("overview.healthyEnabledOnline", { healthy: pool.summary.healthy, enabled: pool.summary.enabled })
              }}
            </el-tag>
            <el-button link class="st-link-btn" @click="emit('manageBackends')">{{ t("overview.manage") }}</el-button>
          </div>
        </header>

        <div class="st-backend-list">
          <div v-for="b in poolBackends" :key="b.id" class="st-backend-row">
            <span class="st-backend-avatar"><Server class="h-3.5 w-3.5" /></span>
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="st-backend-name">{{ b.name }}</span>
                <el-tag class="st-pill" :class="backendState(b).className">
                  {{ backendState(b).label }}
                </el-tag>
              </div>
              <div class="st-backend-url mono" :title="b.url">{{ b.url }}</div>
            </div>
            <div class="st-backend-metrics">
              <span class="mono text-ink-2">
                {{ formatLatencyMs(b.ewmaLatencyMs ?? b.probeLatencyMs) }}
              </span>
              <span>{{ t("admin.weightLabel", { weight: b.weight }) }}</span>
            </div>
          </div>
          <el-empty
            v-if="poolBackends.length === 0"
            :image-size="34"
            :description="t('admin.noBackendsConfiguredYet')"
            class="st-empty-inline"
          >
            <template #image>
              <el-icon class="st-empty-icon"><Server /></el-icon>
            </template>
          </el-empty>
        </div>
      </section>
    </div>

    <section v-if="stats && stats.totalRequests === 0" class="st-flat-section" :aria-label="t('overview.quickStart')">
      <div class="st-card-head-main">
        <span class="st-head-icon st-head-icon--blue"><Activity class="h-3.5 w-3.5" /></span>
        <h2 class="st-card-title">{{ t("overview.getStartedName", { name: branding.name }) }}</h2>
        <el-tag class="st-pill">{{ t("overview.setupSteps") }}</el-tag>
      </div>
      <div class="grid grid-cols-1 gap-2.5 md:grid-cols-3">
        <div class="rounded-card border border-line bg-surface p-3">
          <div class="flex items-center gap-2">
            <el-tag class="st-pill pill-index mono">1</el-tag>
            <p class="text-xs font-medium text-ink">{{ t("overview.configureConversionEntry") }}</p>
          </div>
          <p class="mt-1.5 text-[11px] leading-relaxed text-ink-3">
            {{ t("overview.clientsUsePublic") }} <code class="st-code">/sub</code> {{ t("overview.endpointSubscriptionEntrySetTargetFormat") }} <code class="st-code">target</code> {{ t("overview.passOriginalSubscriptionUrlVia") }} <code class="st-code">url</code> {{ t("overview.sourceUrlSuffix") }}
          </p>
        </div>
        <div class="rounded-card border border-line bg-surface p-3">
          <div class="flex items-center gap-2">
            <el-tag class="st-pill pill-index mono">2</el-tag>
            <p class="text-xs font-medium text-ink">{{ t("overview.prepareConversionBackend") }}</p>
          </div>
          <p class="mt-1.5 text-[11px] leading-relaxed text-ink-3">
            {{ t("overview.linkConverter") }}
          </p>
          <div class="mt-2 flex flex-wrap gap-1.5">
            <UiButton size="sm" variant="quiet" class="h-7 px-2.5" @click="emit('manageBackends')">{{ t("overview.goBackends") }}</UiButton>
            <UiButton size="sm" variant="quiet" class="h-7 px-2.5" @click="emit('manageConverters')">{{ t("admin.installConverter") }}</UiButton>
          </div>
        </div>
        <div class="rounded-card border border-line bg-surface p-3">
          <div class="flex items-center gap-2">
            <el-tag class="st-pill pill-index mono">3</el-tag>
            <p class="text-xs font-medium text-ink">{{ t("overview.viewLogsProtection") }}</p>
          </div>
          <p class="mt-1.5 text-[11px] leading-relaxed text-ink-3">
            {{ t("overview.onceRequestsArriveViewRequestLogs") }}
          </p>
          <div class="mt-2">
            <UiButton size="sm" variant="quiet" class="h-7 px-2.5" @click="emit('jumpToLogs', {})">{{ t("overview.openRequestLogs") }}</UiButton>
          </div>
        </div>
      </div>
    </section>

    <section v-else class="st-ranking-grid" :aria-label="t('overview.topRankings')">
      <div
        v-for="group in rankingGroups"
        :key="group.key"
        class="st-card st-ranking-card st-zone-card"
        :class="`st-zone-card--${group.tone}`"
      >
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span class="st-head-icon" :class="`st-head-icon--${group.tone}`">
              <component :is="group.icon" class="h-3.5 w-3.5" />
            </span>
            <h2 class="st-card-title">{{ group.title }}</h2>
          </div>
          <span class="st-card-meta">{{ t("overview.top5") }}</span>
        </header>

        <div v-if="group.items.length > 0" class="st-rank-list">
          <div
            v-for="(item, idx) in group.items"
            :key="item.value"
            class="st-rank-row group"
            :class="{ 'st-rank-row--geo': group.key === 'ips' }"
          >
            <el-button
              text
              class="st-rank-main"
              :title="t('overview.viewRequestLogsValue', { value: item.value })"
              @click="handleRankClick(group, item.value)"
            >
              <span class="st-rank-index mono">{{ String(idx + 1).padStart(2, "0") }}</span>
              <span class="min-w-0 flex-1">
                <span class="mono st-rank-value">{{ item.value }}</span>
                <span
                  v-if="group.key === 'ips' && ipGeoText(item.value)"
                  class="mt-0.5 block truncate text-[11px] leading-tight text-ink-3"
                  :title="ipGeoText(item.value)"
                >
                  {{ ipGeoText(item.value) }}
                </span>
              </span>
              <span class="mono st-rank-num">{{ item.count }}</span>
            </el-button>
            <UiButton
              variant="danger-quiet"
              size="sm"
              class="!h-7 !px-2 shrink-0"
              :title="group.banTitle"
              :aria-label="group.banTitle"
              @click="emit('quickBan', { type: group.banType, pattern: item.value, reason: group.banReason })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              <span>{{ t("admin.block") }}</span>
            </UiButton>
          </div>
        </div>
        <el-empty v-else :image-size="34" :description="group.empty" class="st-empty-inline">
          <template #image>
            <el-icon class="st-empty-icon"><component :is="group.icon" /></el-icon>
          </template>
        </el-empty>
      </div>
    </section>
  </div>
</template>
