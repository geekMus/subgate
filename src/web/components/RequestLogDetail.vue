<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BlacklistType, RequestLogRecord } from "@shared/types";
import {
  ArrowDown,
  ArrowUp,
  CalendarClock,
  Check,
  CircleAlert,
  Copy,
  Database,
  FileText,
  Gauge,
  Globe,
  Hash,
  Layers,
  Link2,
  MapPin,
  Server,
  Settings2,
  ShieldBan,
  Timer,
} from "lucide-vue-next";
import { computed } from "vue";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import {
  ACTION_META,
  BLACKLIST_TYPE_META,
  formatBytes,
  formatExpireUnix,
  formatLatencyMs,
  requestUrlOf,
  sanitizeConfigUrl,
  sanitizeLogUrl,
  subscriptionFormatLabel,
} from "../format";
import { ipGeoText } from "../ipGeo";
import CodeViewer from "./ui/CodeViewer.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";

const props = defineProps<{
  log: RequestLogRecord;
}>();

const summaryTone = computed<"ok" | "danger" | "warn" | "brand">(() => {
  const action = props.log.action;
  const code = props.log.statusCode;
  if (action === "block" || action === "error" || code >= 500) return "danger";
  if (action === "ratelimit" || code >= 400) return "warn";
  if (code >= 200 && code < 300) return "ok";
  return "brand";
});

function attemptDotClass(outcome: string): string {
  if (outcome === "success") return "is-ok";
  if (outcome === "rate_limited") return "is-warn";
  if (outcome === "client_error") return "";
  return "is-err";
}

const emit = defineEmits<{
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

function subIdCopyKey(id: string): string {
  return `sub-id:${id}`;
}

function subUrlCopyKey(url: string): string {
  return `sub-url:${url}`;
}

function outcomeLabel(outcome: string): string {
  const map: Record<string, string> = {
    success: t("admin.success"),
    client_error: t("logs.clientError"),
    http_5xx: t("logs.backend5xx"),
    rate_limited: t("logs.backendRateLimited"),
    timeout: t("logs.timeout"),
    connect_error: t("logs.connectionFailed"),
    body_error: t("logs.failedReadResponse"),
  };
  return map[outcome] ?? outcome;
}

function outcomeTone(outcome: string): string {
  if (outcome === "success") return "st-pill--ok";
  if (outcome === "client_error") return "";
  if (outcome === "rate_limited") return "st-pill--warn";
  return "st-pill--danger";
}

function cacheMeta(status: string | null): { label: string; className: string } | null {
  if (status === "hit") return { label: t("admin.cacheHit"), className: "st-pill--ok" };
  if (status === "coalesced") return { label: t("admin.requestCoalesced"), className: "st-pill--accent" };
  if (status === "stale") return { label: t("admin.staleCacheFallback"), className: "st-pill--warn" };
  return null;
}

async function copyText(text: string, label = "", key = "") {
  try {
    await copyToClipboard(text);
    if (key) markCopied(key);
    emit("notify", label ? t("common.labelCopied", { label }) : t("admin.copiedClipboard"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}
</script>

<template>
  <div v-if="log" class="log-detail">
    <section class="log-summary" :class="`is-${summaryTone}`" :aria-label="t('logs.requestSummary')">
      <div class="log-summary-bg" aria-hidden="true" />
      <div class="log-summary-tags">
        <el-tag class="st-pill st-pill--dot" :class="ACTION_META[log.action].className">
          {{ ACTION_META[log.action].label }}
          <span class="mono log-status-code">{{ log.statusCode }}</span>
        </el-tag>
        <el-tag
          v-if="log.responseKind === 'subscription'"
          class="st-pill st-pill--dot st-pill--ok"
          :title="t('logs.recognizedResponse')"
        >
          {{ t("admin.subscriptionResponse") }}
        </el-tag>
        <el-tag
          v-else-if="log.responseKind === 'other'"
          class="st-pill st-pill--dot"
          :title="t('logs.missingTrafficInfo')"
        >
          {{ t("logs.nonSubscriptionResponse") }}
        </el-tag>
        <el-tag
          v-if="log.cacheStatus && cacheMeta(log.cacheStatus)"
          class="st-pill"
          :class="cacheMeta(log.cacheStatus)!.className"
        >
          {{ cacheMeta(log.cacheStatus)!.label }}
        </el-tag>
        <el-tag
          v-if="log.shortCode"
          class="st-pill st-pill--accent"
          :title="t('logs.accessedViaShortLink')"
        >
          <Link2 class="h-3 w-3" />
          {{ t("admin.shortLinks") }} <span class="mono">{{ log.shortCode }}</span>
        </el-tag>
      </div>
      <div class="log-stat-grid">
        <div class="log-stat-cell log-tone--blue">
          <span class="log-stat-icon"><Timer class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("common.latency") }}</span>
            <span class="log-stat-value mono">{{ formatLatencyMs(log.latencyMs) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--teal">
          <span class="log-stat-icon"><FileText class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("common.responseSize") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.responseBytes) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--violet">
          <span class="log-stat-icon"><Server class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("admin.backends") }}</span>
            <span class="log-stat-value" :title="log.backendName || undefined">{{ log.backendName || "—" }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--amber">
          <span class="log-stat-icon"><Layers class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label" :title="t('logs.nodeCountHint')">{{ t("logs.subscriptionNodes") }}</span>
            <span class="log-stat-value mono">{{ log.nodeCount != null ? log.nodeCount : "—" }}</span>
          </div>
        </div>
      </div>
    </section>

    <section v-if="log.matchedRuleValue" class="log-matched" role="note">
      <span class="log-matched-icon"><ShieldBan class="h-4 w-4" /></span>
      <div class="log-matched-copy">
        <p class="log-matched-title">{{ t("logs.matchedBlacklistRule") }} <span class="mono">#{{ log.matchedRuleId }}</span></p>
        <p class="log-matched-rule">
          <span class="log-rule-type">
            [{{ log.matchedRuleType ? (BLACKLIST_TYPE_META[log.matchedRuleType]?.label ?? log.matchedRuleType) : t("common.rule") }}]
          </span>
          <span>{{ log.matchedRuleValue }}</span>
        </p>
      </div>
    </section>

    <section v-if="log.attempts && log.attempts.length > 0" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--blue"><Server class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">
          {{ log.failover ? t("logs.failoverCount", { count: log.attemptCount }) : t("logs.backendAttempts") }}
        </h3>
        <UiHelpTip
          v-if="log.failover"
          :title="t('common.failover')"
          :text="t('logs.failoverTriedCountBackend', { count: log.attemptCount })"
        />
        <span v-else class="log-count">{{ t("admin.times", { count: log.attempts.length }) }}</span>
      </header>
      <div class="log-card">
        <div v-for="(attempt, idx) in log.attempts" :key="idx" class="log-attempt-row">
          <span class="log-attempt-dot" :class="attemptDotClass(attempt.outcome)" aria-hidden="true" />
          <span class="log-attempt-index mono">#{{ idx + 1 }}</span>
          <span class="log-attempt-name">{{ attempt.backendName }}</span>
          <el-tag class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
            {{ outcomeLabel(attempt.outcome) }}
          </el-tag>
          <span class="log-attempt-metrics mono">
            <span v-if="attempt.status">{{ attempt.status }}</span>
            <span>{{ formatLatencyMs(attempt.latencyMs) }}</span>
          </span>
          <span v-if="attempt.error" class="log-attempt-error" :title="attempt.error">
            {{ attempt.error }}
          </span>
        </div>
      </div>
    </section>

    <section class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--teal"><FileText class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("logs.requestInformation") }}</h3>
      </header>
      <div class="log-card log-request-card">
        <div class="log-field-block">
          <span class="log-field-label">{{ t("logs.requestUrl") }}</span>
          <div class="log-code-box log-code-box--primary log-code-box--action">
            <code class="log-url-code">{{ requestUrlOf(log) }}</code>
            <button
              type="button"
              class="log-copy-btn"
              :class="{ 'is-copied': isCopied('request-url') }"
              :title="isCopied('request-url') ? t('logs.requestUrlCopied') : t('logs.copyFullRequestUrl')"
              :aria-label="isCopied('request-url') ? t('logs.requestUrlCopied') : t('logs.copyFullRequestUrl')"
              @click="copyText(requestUrlOf(log), t('logs.requestUrl'), 'request-url')"
            >
              <Check v-if="isCopied('request-url')" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("request-url") ? t("common.copied") : t("common.copy") }}
            </button>
          </div>
        </div>

        <div v-if="log.shortCode || (log.resolvedUrl && sanitizeLogUrl(log.resolvedUrl))" class="log-field-block">
          <span class="log-field-label">{{ t("logs.targetConversionLink") }}</span>
          <div v-if="log.resolvedUrl && sanitizeLogUrl(log.resolvedUrl)" class="log-code-box log-code-box--action">
            <code class="log-url-code">{{ sanitizeLogUrl(log.resolvedUrl) }}</code>
            <button
              type="button"
              class="log-copy-btn"
              :class="{ 'is-copied': isCopied('resolved-url') }"
              :title="isCopied('resolved-url') ? t('admin.conversionLinkCopied') : t('logs.copyTargetConversionLink')"
              :aria-label="isCopied('resolved-url') ? t('admin.conversionLinkCopied') : t('logs.copyTargetConversionLink')"
              @click="copyText(sanitizeLogUrl(log.resolvedUrl), t('admin.conversionLink'), 'resolved-url')"
            >
              <Check v-if="isCopied('resolved-url')" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("resolved-url") ? t("common.copied") : t("common.copy") }}
            </button>
          </div>
          <p v-else class="log-inline-empty">{{ t("logs.notRecorded") }}</p>
          <p class="log-field-hint">{{ t("logs.fullConversionLinkCorrespondingAccessVia") }}</p>
        </div>

        <dl class="log-info-grid">
          <div v-if="log.shortCode" class="log-info-item">
            <dt>{{ t("logs.shortLinkPath") }}</dt>
            <dd class="mono">/d/{{ log.shortCode }}</dd>
          </div>
          <div class="log-info-item">
            <dt>{{ t("admin.clientIp") }}</dt>
            <dd class="log-ip-dd">
              <span class="mono font-semibold text-ink">{{ log.clientIp }}</span>
              <span v-if="ipGeoText(log.clientIp)" class="log-geo">
                <MapPin class="h-3 w-3 shrink-0" aria-hidden="true" />
                <span>{{ ipGeoText(log.clientIp) }}</span>
              </span>
            </dd>
          </div>
          <div class="log-info-item">
            <dt>{{ t("logs.method") }}</dt>
            <dd class="mono">{{ log.method }}</dd>
          </div>
          <div class="log-info-item">
            <dt class="st-label st-label--help">
              {{ t("logs.targetFormat") }}
              <UiHelpTip
                v-if="log.target"
                :title="t('logs.targetFormat')"
                :text="t('logs.targetValueHelp', { value: log.target })"
              />
            </dt>
            <dd :title="log.target">{{ subscriptionFormatLabel(log.target) || "—" }}</dd>
          </div>
          <div class="log-info-item log-info-item--wide">
            <dt class="st-label st-label--help">
              {{ t("admin.clientIdentifierUa") }}
              <UiHelpTip :title="t('admin.clientIdentifierUa')" :text="t('admin.clientIdentifierHelp')" />
            </dt>
            <dd class="mono">{{ log.userAgent || "—" }}</dd>
          </div>
        </dl>
      </div>
    </section>

    <section class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--violet"><Hash class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("admin.subscriptionId") }}</h3>
        <span class="log-count">{{ log.subIds.length }}</span>
      </header>
      <div v-if="log.subIds.length > 0" class="log-card">
        <div v-for="id in log.subIds" :key="id" class="log-list-row">
          <span class="log-list-main mono">{{ id }}</span>
          <div class="log-row-actions">
            <button
              type="button"
              class="log-text-btn"
              :class="{ 'is-copied': isCopied(subIdCopyKey(id)) }"
              :title="isCopied(subIdCopyKey(id)) ? t('admin.subscriptionIdCopied') : t('logs.copySubscriptionId')"
              :aria-label="isCopied(subIdCopyKey(id)) ? t('admin.subscriptionIdCopied') : t('logs.copySubscriptionId')"
              @click="copyText(id, t('admin.subscriptionId'), subIdCopyKey(id))"
            >
              <Check v-if="isCopied(subIdCopyKey(id))" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied(subIdCopyKey(id)) ? t("common.copied") : t("common.copy") }}
            </button>
            <button
              type="button"
              class="log-text-btn log-text-btn--danger"
              :title="t('admin.addSubscriptionIdBlacklist')"
              :aria-label="t('admin.addSubscriptionIdBlacklist')"
              @click="emit('quickBan', { type: 'sub_id', pattern: id, reason: t('logs.logId', { id: log.id }) })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              <span>{{ t("admin.addBlacklist") }}</span>
            </button>
          </div>
        </div>
      </div>
      <p v-else class="log-empty-card">
        {{ log.responseKind === "other" ? t("logs.noSubscriptionIdRecognizedBackendResponse") : t("logs.noSubscriptionIdRecognized") }}
      </p>
    </section>

    <section class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--cyan"><Link2 class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("logs.upstreamSubscriptionUrl") }}</h3>
        <span class="log-count">{{ log.subUrls.length }}</span>
      </header>
      <div v-if="log.subUrls.length > 0" class="log-card">
        <div v-for="u in log.subUrls" :key="u" class="log-url-row">
          <code class="log-url-code">{{ u }}</code>
          <div class="log-row-actions">
            <button
              type="button"
              class="log-text-btn"
              :class="{ 'is-copied': isCopied(subUrlCopyKey(u)) }"
              :title="isCopied(subUrlCopyKey(u)) ? t('common.subscriptionUrlCopied') : t('common.copySubscriptionUrl')"
              :aria-label="isCopied(subUrlCopyKey(u)) ? t('common.subscriptionUrlCopied') : t('common.copySubscriptionUrl')"
              @click="copyText(u, t('common.subscriptionUrl'), subUrlCopyKey(u))"
            >
              <Check v-if="isCopied(subUrlCopyKey(u))" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied(subUrlCopyKey(u)) ? t("common.copied") : t("common.copy") }}
            </button>
            <button
              type="button"
              class="log-text-btn log-text-btn--danger"
              :title="t('logs.addSubscriptionUrlBlacklist')"
              @click="emit('quickBan', { type: 'url', pattern: u, reason: t('logs.logId', { id: log.id }) })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              {{ t("admin.addBlacklist") }}
            </button>
          </div>
        </div>
      </div>
      <p v-else class="log-empty-card">
        {{ log.responseKind === "other" ? t("logs.unrecognizedResponse") : t("logs.noSubscriptionUrlParameterRecognized") }}
      </p>
    </section>

    <section v-if="log.subDomains.length > 0" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--amber"><Globe class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("logs.upstreamSubscriptionDomain") }}</h3>
        <span class="log-count">{{ log.subDomains.length }}</span>
        <span class="log-section-hint">{{ t("logs.clickDomainAddBlacklist") }}</span>
      </header>
      <div class="log-domain-list">
        <button
          v-for="d in log.subDomains"
          :key="d"
          type="button"
          class="log-domain-chip"
          :title="t('logs.clickAddDomainBlacklist')"
          @click="emit('quickBan', { type: 'domain', pattern: d, reason: t('logs.logId', { id: log.id }) })"
        >
          <span class="mono">{{ d }}</span>
          <ShieldBan class="h-3 w-3" />
        </button>
      </div>
    </section>

    <section v-if="sanitizeConfigUrl(log.configUrl)" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--blue"><Settings2 class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("admin.ruleUrl") }}</h3>
      </header>
      <div class="log-card log-code-card log-code-box--action">
        <code class="log-url-code">{{ sanitizeConfigUrl(log.configUrl) }}</code>
        <button
          type="button"
          class="log-copy-btn"
          :class="{ 'is-copied': isCopied('config-url') }"
          :title="isCopied('config-url') ? t('logs.ruleUrlCopied') : t('logs.copyRuleUrl')"
          :aria-label="isCopied('config-url') ? t('logs.ruleUrlCopied') : t('logs.copyRuleUrl')"
          @click="copyText(sanitizeConfigUrl(log.configUrl), t('admin.ruleUrl'), 'config-url')"
        >
          <Check v-if="isCopied('config-url')" class="h-3.5 w-3.5" />
          <Copy v-else class="h-3.5 w-3.5" />
          {{ isCopied("config-url") ? t("common.copied") : t("common.copy") }}
        </button>
      </div>
    </section>

    <section v-if="log.userinfo" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--green"><Gauge class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("logs.subscriptionTraffic") }}</h3>
      </header>
      <div class="log-stat-grid log-usage-grid">
        <div class="log-stat-cell log-tone--blue">
          <span class="log-stat-icon"><ArrowUp class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("logs.upload") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.userinfo.upload ?? 0) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--teal">
          <span class="log-stat-icon"><ArrowDown class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("logs.download") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.userinfo.download ?? 0) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--violet">
          <span class="log-stat-icon"><Database class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("logs.total") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.userinfo.total ?? 0) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--amber">
          <span class="log-stat-icon"><CalendarClock class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("admin.expires") }}</span>
            <span class="log-stat-value mono">{{ formatExpireUnix(log.userinfo.expire) }}</span>
          </div>
        </div>
      </div>
    </section>

    <section v-if="log.errorMessage" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--rose"><CircleAlert class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("logs.errorMessage") }}</h3>
      </header>
      <CodeViewer
        :code="log.errorMessage"
        language="log"
        tone="error"
        :title="t('admin.errorDetails')"
        height-mode="auto"
        :show-line-numbers="false"
        hide-count
        wrap-default
        @copied="emit('notify', t('admin.errorDetailsCopied'), 'ok')"
        @copy-error="emit('notify', t('common.copyFailed'), 'err')"
      />
    </section>
  </div>
</template>

<style scoped>
.log-detail {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
  color: var(--st-ink);
  font-size: 12px;
  line-height: 1.5;
}

.log-summary {
  position: relative;
  display: grid;
  gap: 11px;
  min-width: 0;
  padding: 13px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 13px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.log-summary.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 28%, var(--st-line));
}
.log-summary.is-danger {
  border-color: color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
}
.log-summary.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 32%, var(--st-line));
}
.log-summary.is-brand {
  border-color: color-mix(in srgb, var(--st-brand) 28%, var(--st-line));
}
.log-summary-bg {
  position: absolute;
  inset: 0;
  pointer-events: none;
  background-image:
    radial-gradient(240px 130px at 94% 0%, color-mix(in srgb, var(--st-brand) 14%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-ink-3) 14%, transparent) 1px, transparent 1px);
  background-size: 100% 100%, 16px 16px;
  mask-image: linear-gradient(125deg, transparent 22%, rgba(0, 0, 0, 0.5) 100%);
  -webkit-mask-image: linear-gradient(125deg, transparent 22%, rgba(0, 0, 0, 0.5) 100%);
}
.log-summary.is-ok .log-summary-bg {
  background-image:
    radial-gradient(240px 130px at 94% 0%, color-mix(in srgb, var(--st-ok) 15%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-ok) 20%, transparent) 1px, transparent 1px);
}
.log-summary.is-danger .log-summary-bg {
  background-image:
    radial-gradient(240px 130px at 94% 0%, color-mix(in srgb, var(--st-danger) 15%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-danger) 20%, transparent) 1px, transparent 1px);
}
.log-summary.is-warn .log-summary-bg {
  background-image:
    radial-gradient(240px 130px at 94% 0%, color-mix(in srgb, var(--st-warn) 16%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-warn) 20%, transparent) 1px, transparent 1px);
}
.log-summary-tags,
.log-summary .log-stat-grid {
  position: relative;
  z-index: 1;
}
.log-summary-tags {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.log-status-code {
  margin-left: 2px;
  font-weight: 500;
  opacity: 0.72;
}
.log-stat-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  margin: 0;
  min-width: 0;
}
.log-tone--blue {
  --tone: var(--st-brand);
  --tone-soft: var(--st-brand-soft);
}
.log-tone--teal {
  --tone: var(--st-teal);
  --tone-soft: var(--st-teal-soft);
}
.log-tone--violet {
  --tone: var(--st-violet);
  --tone-soft: var(--st-violet-soft);
}
.log-tone--cyan {
  --tone: var(--st-cyan);
  --tone-soft: var(--st-cyan-soft);
}
.log-tone--amber {
  --tone: var(--st-warn);
  --tone-soft: var(--st-warn-soft);
}
.log-tone--green {
  --tone: var(--st-ok);
  --tone-soft: var(--st-ok-soft);
}
.log-tone--rose {
  --tone: var(--st-danger);
  --tone-soft: var(--st-danger-soft);
}
.log-stat-cell {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg) 90%, var(--st-bg-soft));
  box-shadow: var(--st-shadow-1);
}
.log-stat-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 26px;
  height: 26px;
  border: 1px solid color-mix(in srgb, var(--tone) 26%, transparent);
  border-radius: 7px;
  background: var(--tone-soft);
  color: var(--tone);
}
.log-stat-body {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.log-stat-label {
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.35;
}
.log-stat-value {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.log-usage-grid {
  margin: 0;
}

.log-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}
.log-section-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
}
.log-section-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 24px;
  height: 24px;
  border: 1px solid color-mix(in srgb, var(--tone) 26%, transparent);
  border-radius: 7px;
  background: var(--tone-soft);
  color: var(--tone);
}
.log-section-title {
  display: inline-flex;
  align-items: center;
  margin: 0;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
}
.log-count {
  display: inline-flex;
  align-items: center;
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--st-bg-sink);
  color: var(--st-ink-2);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
  font-variant-numeric: tabular-nums;
}
.log-section-hint {
  margin-left: auto;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}

.log-card {
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.log-matched {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
  padding: 12px 14px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-danger-soft) 68%, var(--st-bg));
}
.log-matched-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-danger-soft) 80%, var(--st-bg));
  color: var(--st-danger);
}
.log-matched-copy {
  min-width: 0;
}
.log-matched-title {
  margin: 0;
  color: var(--st-danger);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
}
.log-matched-rule {
  margin: 6px 0 0 3px;
  padding-left: 10px;
  border-left: 2px solid color-mix(in srgb, var(--st-danger) 32%, transparent);
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
.log-rule-type {
  display: inline-flex;
  align-items: center;
  margin-right: 5px;
  padding: 1px 6px;
  border-radius: 5px;
  background: color-mix(in srgb, var(--st-danger-soft) 76%, var(--st-bg));
  color: var(--st-danger);
  font-family: var(--st-font-body);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
}

.log-attempt-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  min-width: 0;
  padding: 9px 12px;
}
.log-attempt-row + .log-attempt-row {
  border-top: 1px solid var(--st-line);
}
.log-attempt-dot {
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--st-ink-3);
}
.log-attempt-dot.is-ok {
  background: var(--st-ok);
  box-shadow: 0 0 0 3px var(--st-ok-soft);
}
.log-attempt-dot.is-warn {
  background: var(--st-warn);
  box-shadow: 0 0 0 3px var(--st-warn-soft);
}
.log-attempt-dot.is-err {
  background: var(--st-danger);
  box-shadow: 0 0 0 3px var(--st-danger-soft);
}
.log-attempt-index {
  flex: none;
  min-width: 20px;
  color: var(--st-ink-3);
  font-size: 11px;
}
.log-attempt-name {
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
  overflow-wrap: anywhere;
}
.log-attempt-metrics {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.log-attempt-error {
  flex: 0 0 calc(100% - 30px);
  margin-left: 30px;
  padding-left: 10px;
  border-left: 2px solid color-mix(in srgb, var(--st-danger) 30%, transparent);
  color: var(--st-danger);
  font-size: 11px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.log-request-card {
  display: grid;
}
.log-field-block {
  display: grid;
  gap: 6px;
  min-width: 0;
  padding: 12px 14px;
}
.log-field-block + .log-field-block {
  border-top: 1px solid var(--st-line);
}
.log-field-label {
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.4;
}
.log-code-box {
  min-width: 0;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
}
.log-code-box--primary {
  border-color: color-mix(in srgb, var(--st-brand) 24%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand-soft) 22%, var(--st-bg));
}
.log-code-box--action {
  display: flex;
  align-items: flex-start;
  gap: 6px;
}
.log-code-box--action > .log-url-code {
  flex: 1 1 auto;
  min-width: 0;
  padding-top: 3px;
}
.log-url-code {
  display: block;
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.65;
  overflow-wrap: anywhere;
  word-break: break-word;
}
.log-field-hint {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
}
.log-inline-empty {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
}
.log-info-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px 16px;
  margin: 0;
  padding: 12px 14px;
  border-top: 1px solid var(--st-line);
}
.log-info-item {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.log-info-item dt {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}
.log-info-item dd {
  margin: 0;
  color: var(--st-ink);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}
.log-info-item--wide {
  grid-column: 1 / -1;
}
.log-ip-dd {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
}
.log-geo {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  max-width: 100%;
  min-height: 20px;
  padding: 2px 7px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 26%, transparent);
  border-radius: 10px;
  background: var(--st-teal-soft);
  color: var(--st-teal);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.3;
  white-space: normal;
  overflow-wrap: anywhere;
  word-break: break-word;
}
.log-geo svg {
  flex: none;
}

.log-copy-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  min-height: 26px;
  padding: 0 6px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-copy-btn svg {
  color: var(--st-brand);
}
.log-copy-btn.is-copied,
.log-copy-btn.is-copied svg,
.log-text-btn.is-copied,
.log-text-btn.is-copied svg {
  color: var(--st-ok);
}
.log-copy-btn:focus-visible,
.log-text-btn:focus-visible,
.log-icon-btn:focus-visible,
.log-domain-chip:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
@media (hover: hover) and (pointer: fine) {
  .log-copy-btn:hover,
  .log-text-btn:hover,
  .log-icon-btn:hover {
    border-color: var(--st-line);
    background: var(--st-bg);
    color: var(--st-ink);
  }
  .log-text-btn--danger:hover,
  .log-icon-btn--danger:hover {
    border-color: color-mix(in srgb, var(--st-danger) 26%, var(--st-line));
    background: var(--st-danger-soft);
    color: var(--st-danger);
  }
  .log-domain-chip:hover {
    border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
    background: var(--st-danger-soft);
    color: var(--st-danger);
  }
}

.log-list-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-width: 0;
  padding: 9px 12px;
}
.log-list-row + .log-list-row,
.log-url-row + .log-url-row {
  border-top: 1px solid var(--st-line);
}
.log-list-main {
  min-width: 0;
  color: var(--st-ink);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
.log-url-row {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 11px 12px;
}
.log-row-actions {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px;
}
.log-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-icon-btn--danger {
  color: var(--st-ink-3);
}
.log-text-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 28px;
  padding: 0 8px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-text-btn--danger:hover {
  color: var(--st-danger);
}

.log-domain-list {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
}
.log-domain-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 28px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-domain-chip svg {
  opacity: 0.7;
}

.log-code-card {
  padding: 12px 14px;
}
.log-empty-card {
  margin: 0;
  padding: 10px 12px;
  border: 1px dashed var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}

@media (max-width: 720px) {
  .log-stat-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
@media (max-width: 560px) {
  .log-detail {
    gap: 14px;
  }
  .log-summary {
    padding: 11px;
  }
  .log-attempt-error {
    flex: 1 0 100%;
    margin-left: 0;
  }
  .log-info-grid {
    grid-template-columns: 1fr;
    gap: 10px;
  }
  .log-info-item--wide {
    grid-column: auto;
  }
  .log-section-hint {
    width: 100%;
    margin-left: 0;
  }
  .log-copy-btn,
  .log-text-btn,
  .log-domain-chip,
  .log-icon-btn {
    min-height: 34px;
  }
  .log-icon-btn {
    width: 34px;
    height: 34px;
  }
}
@media (prefers-reduced-motion: reduce) {
  .log-copy-btn,
  .log-text-btn,
  .log-icon-btn,
  .log-domain-chip {
    transition: none;
  }
}
</style>
