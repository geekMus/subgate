<script setup lang="ts">
import { locale, t } from "@shared/i18n";
import type {
  ReleaseNoteItem,
  VersionCheckResponse,
  VersionNotesMode,
} from "@shared/types";
import {
  AlertTriangle,
  ArrowRight,
  Bug,
  CheckCircle2,
  Clock,
  Cpu,
  ExternalLink,
  GitCommitHorizontal,
  Loader2,
  Package,
  RefreshCw,
  ScrollText,
  Server,
  Star,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import { branding } from "../branding";
import { formatTime } from "../format";
import { formatVersionLabel } from "../project";
import { buildUpdateSummary, sanitizeHttpUrl } from "../utils/releaseNotes";
import ReleaseInlineTokens from "./ReleaseInlineTokens.vue";
import SelfUpdatePanel from "./SelfUpdatePanel.vue";
import BrandMark from "./ui/BrandMark.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

const REPO_URL = "https://github.com/geekMus/subgate";
const IMAGE_URL = "https://github.com/geekMus/subgate/pkgs/container/subgate";
const IMAGE_NAME = "ghcr.io/geekmus/subgate";

const props = withDefaults(
  defineProps<{
    open: boolean;
    info: VersionCheckResponse | null;
    loading: boolean;
    backendCount?: number;
  }>(),
  { backendCount: 0 },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  refresh: [];
  openNetwork: [];
  openChangelog: [mode: VersionNotesMode];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const cachedPendingNotes = ref<ReleaseNoteItem[]>([]);
const cachedPendingTotal = ref(0);
const cachedPendingBreaking = ref(false);
const previewReleases = ref<ReleaseNoteItem[]>([]);
const previewTotal = ref(0);
const previewLoading = ref(false);
const previewError = ref("");
let previewRequestSeq = 0;

const previewMode = computed<VersionNotesMode>(() =>
  props.info?.updateAvailable ? "pending" : "recent",
);

async function loadPreviewNotes(): Promise<void> {
  if (!props.open) return;
  const seq = ++previewRequestSeq;
  previewLoading.value = true;
  previewError.value = "";
  const mode = previewMode.value;
  try {
    const payload = await api.getVersionNotes({
      mode,
      limit: mode === "pending" ? 20 : 5,
      lang: locale.value,
    });
    if (seq !== previewRequestSeq) return;
    if (!payload.ok && payload.releases.length === 0 && payload.error) {
      previewError.value = payload.error;
    }
    previewReleases.value = payload.releases ?? [];
    previewTotal.value = payload.total ?? payload.releases?.length ?? 0;
    if (mode === "pending") {
      const pending = previewReleases.value.filter((item) => item.pending);
      cachedPendingNotes.value = pending;
      cachedPendingTotal.value =
        payload.fromVersion && payload.toVersion ? payload.total : pending.length;
      cachedPendingBreaking.value = pending.some((item) => item.hasBreaking);
    } else {
      cachedPendingNotes.value = [];
      cachedPendingTotal.value = 0;
      cachedPendingBreaking.value = false;
    }
  } catch (err) {
    if (seq !== previewRequestSeq) return;
    previewError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (seq === previewRequestSeq) previewLoading.value = false;
  }
}

watch(
  () => [props.open, previewMode.value, props.info?.latest, props.info?.checkedAt, locale.value] as const,
  ([isOpen], prev) => {
    if (!isOpen) return;
    const prevOpen = prev?.[0] ?? false;
    const prevMode = prev?.[1];
    const prevLatest = prev?.[2];
    const prevChecked = prev?.[3];
    const prevLocale = prev?.[4];
    if (
      !prevOpen ||
      prevMode !== previewMode.value ||
      prevLatest !== props.info?.latest ||
      prevChecked !== props.info?.checkedAt ||
      prevLocale !== locale.value
    ) {
      void loadPreviewNotes();
    }
  },
  { immediate: true },
);

const pendingReleaseCount = computed(() =>
  Math.max(props.info?.pendingReleaseCount ?? 0, cachedPendingTotal.value),
);

const hasPendingBreaking = computed(() =>
  Boolean(props.info?.hasBreakingChanges || cachedPendingBreaking.value),
);

const effectivePreviewReleases = computed<ReleaseNoteItem[]>(() => {
  if (previewReleases.value.length > 0) return previewReleases.value;
  if (
    !previewLoading.value &&
    previewMode.value === "pending" &&
    props.info?.releaseNotes?.trim()
  ) {
    return [
      {
        version: props.info.latest || props.info.current || "latest",
        title: props.info.releaseTitle?.trim() || t("shell.releaseNotes"),
        notes: props.info.releaseNotes.trim(),
        url: sanitizeHttpUrl(props.info.releaseUrl ?? "") ?? `${repoUrl.value}/releases`,
        publishedAt: props.info.publishedAt ?? null,
        pending: true,
        hasBreaking: Boolean(props.info.hasBreakingChanges),
      },
    ];
  }
  return [];
});

const previewSummary = computed(() => {
  if (effectivePreviewReleases.value.length === 0) return null;
  return buildUpdateSummary(
    effectivePreviewReleases.value,
    previewTotal.value || effectivePreviewReleases.value.length,
    repoUrl.value,
    3,
  );
});

const showPreviewBreaking = computed(() => {
  if (previewMode.value === "pending") {
    return hasPendingBreaking.value || Boolean(previewSummary.value && previewSummary.value.breakingCount > 0);
  }
  return Boolean(previewSummary.value && previewSummary.value.breakingCount > 0);
});

const showPreviewVersionMeta = computed(() => effectivePreviewReleases.value.length > 1);

const currentLabel = computed(() => formatVersionLabel(props.info?.current ?? ""));
const latestLabel = computed(() => (props.info?.latest ? formatVersionLabel(props.info.latest) : ""));
function shortDigest(raw?: string | null): string {
  if (!raw) return "—";
  const trimmed = raw.trim();
  const colon = trimmed.indexOf(":");
  if (colon > 0 && trimmed.length > colon + 13) {
    return `${trimmed.slice(0, colon + 13)}…`;
  }
  return trimmed;
}

const checkBasis = computed(() => props.info?.checkBasis ?? null);
const checkBasisLabel = computed(() => {
  if (checkBasis.value === "digest") {
    return props.info?.imageTag
      ? t("shell.imageDigestComparisonImageTag")
      : t("shell.imageDigestComparison");
  }
  if (checkBasis.value === "tag") return t("shell.versionTagComparisonFallback");
  if (checkBasis.value === "unknown") return t("shell.undetermined");
  return "—";
});

const status = computed(() => {
  if (props.loading && !props.info) return { label: t("shell.checking"), className: "", tone: "idle", dot: true, pulse: true };
  if (!props.info) return { label: t("admin.notCheckedYet"), className: "", tone: "idle", dot: false, pulse: false };
  if (props.info.error) return { label: t("shell.checkFailed"), className: "st-pill--warn", tone: "warn", dot: true, pulse: false };
  if (props.info.checkBasis === "unknown") return { label: t("shell.statusUnknown"), className: "st-pill--warn", tone: "warn", dot: true, pulse: false };
  if (props.info.updateAvailable) {
    return {
      label: props.info.checkBasis === "digest" ? t("shell.imageUpdateAvailable") : t("shell.updateAvailable"),
      className: "st-pill--accent",
      tone: "update",
      dot: true,
      pulse: true,
    };
  }
  return { label: t("shell.upDate"), className: "st-pill--ok", tone: "ok", dot: false, pulse: false };
});

const commitShort = computed(() => {
  const raw = props.info?.commit?.trim();
  if (!raw || raw === "unknown") return "";
  return raw.slice(0, 7);
});

const platformText = computed(() => {
  const os = props.info?.os?.trim();
  const arch = props.info?.arch?.trim();
  if (os && arch && os !== "unknown" && arch !== "unknown") return `${os}/${arch}`;
  return "";
});

const digestMatchState = computed<"match" | "diff" | null>(() => {
  const local = props.info?.localDigest?.trim();
  const remote = props.info?.remoteDigest?.trim();
  if (!local || !remote) return null;
  return local === remote ? "match" : "diff";
});

const repoUrl = computed(() => props.info?.repoUrl || REPO_URL);
const repoStarUrl = computed(() => repoUrl.value);
const imageUrl = computed(() => props.info?.imageUrl || IMAGE_URL);
const imageName = computed(() => props.info?.image || IMAGE_NAME);
// 完整镜像引用（含标签），避免只展示 ":latest" 这类片段
const imageRef = computed(() =>
  props.info?.imageTag ? `${imageName.value}:${props.info.imageTag}` : imageName.value,
);

// 一键生成脱敏问题反馈链接：仅携带版本、构建与统计信息，严禁包含任何订阅链接、Token、域名或密码。
const reportIssueUrl = computed(() => {
  const lines = [
    "### Environment (redacted)",
    `- Version: ${currentLabel.value || "unknown"}`,
    `- Commit: ${props.info?.commit || "unknown"} (${props.info?.branch || "unknown"})`,
    `- Platform: ${props.info?.os || "unknown"}/${props.info?.arch || "unknown"}`,
    `- Backends configured: ${props.backendCount}`,
    `- Locale: ${locale.value}`,
    "",
    "### Description",
    "<!-- Please describe the issue and steps to reproduce -->",
  ];
  const params = new URLSearchParams({
    title: `[Bug] ${currentLabel.value || "Subgate"}: `,
    body: lines.join("\n"),
  });
  return `${repoUrl.value.replace(/\/$/, "")}/issues/new?${params.toString()}`;
});
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('shell.versionInformation')"
    :description="t('shell.viewCurrentVersionCheckUpdatesOpen')"
    size="lg"
    @update:open="emit('update:open', $event)"
  >
    <div class="st-ver-hero" :class="`is-${status.tone}`">
      <div class="st-ver-hero-bg" aria-hidden="true" />
      <div class="st-ver-hero-top">
        <div class="st-ver-hero-brand">
          <div class="st-ver-emblem">
            <BrandMark size="lg" />
          </div>
          <div class="st-ver-hero-copy">
            <div class="st-ver-hero-eyebrow">
              <span>{{ branding.name }}</span>
              <span class="st-ver-eyebrow-sep" aria-hidden="true">·</span>
              <span>{{ t("shell.currentVersion") }}</span>
            </div>
            <div class="st-ver-version-row">
              <span class="st-ver-version-value mono">{{ currentLabel || "—" }}</span>
              <span
                v-if="info?.updateAvailable && latestLabel && info.checkBasis !== 'digest' && latestLabel !== currentLabel"
                class="st-ver-transition mono"
              >
                <ArrowRight class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                <span>{{ latestLabel }}</span>
              </span>
            </div>
          </div>
        </div>
        <span
          class="st-ver-status-pill shrink-0"
          :class="[`is-${status.tone}`, { 'is-pulse': status.pulse }]"
        >
          <span v-if="status.dot" class="st-ver-status-dot" aria-hidden="true" />
          <CheckCircle2 v-else-if="status.tone === 'ok'" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{{ status.label }}</span>
        </span>
      </div>

      <div v-if="commitShort || platformText || info?.checkedAt" class="st-ver-hero-meta">
        <span v-if="commitShort" class="st-ver-meta-chip mono" :title="info?.commit">
          <GitCommitHorizontal class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{{ commitShort }}</span>
          <template v-if="info?.branch && info.branch !== 'unknown'">
            <span class="st-ver-meta-dim">/ {{ info.branch }}</span>
          </template>
        </span>
        <span v-if="platformText" class="st-ver-meta-chip mono">
          <Cpu class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{{ platformText }}</span>
        </span>
        <span class="st-ver-meta-chip">
          <Clock class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{{ info?.checkedAt ? formatTime(info.checkedAt) : t("admin.notCheckedYet") }}</span>
        </span>
      </div>

      <div v-if="info?.updateAvailable" class="st-ver-callout is-update">
        <p class="st-ver-callout-title">
          {{ info.checkBasis === "digest" ? t("shell.imageUpdateAvailable") : t("shell.updateAvailable") }}
          <span v-if="info.checkBasis !== 'digest' && latestLabel" class="mono">{{ latestLabel }}</span>
          <span v-if="pendingReleaseCount > 1" class="st-ver-callout-badge">
            {{ t("shell.notesSpanBadge", { count: pendingReleaseCount }) }}
          </span>
        </p>
        <p class="st-ver-callout-text">
          {{
            info.checkBasis === "digest"
              ? t("shell.runningImageDigestDiffersRemoteImage", { ref: imageRef })
              : t("shell.versionBehindLatestReleasePullLatest", { image: imageName })
          }}
        </p>
      </div>
      <div v-else-if="info?.error" class="st-ver-callout is-warn">
        {{ t("shell.failedCheckUpdatesError", { error: info.error }) }}
      </div>
      <div v-if="!info?.error && info?.fallbackReason" class="st-ver-callout is-muted">
        {{ t("shell.couldNotCompareImageDigestsFell", { reason: info.fallbackReason }) }}
      </div>
    </div>

    <section class="st-ver-changelog-card" :aria-label="t('shell.changelogPreviewTitle')">
      <div class="st-ver-changelog-head">
        <div class="st-ver-changelog-title-row">
          <ScrollText class="h-3.5 w-3.5 shrink-0 st-ver-changelog-icon" aria-hidden="true" />
          <span class="st-ver-changelog-title">{{ t("shell.changelogPreviewTitle") }}</span>
          <span v-if="showPreviewBreaking" class="st-ver-micro-badge is-breaking">
            <AlertTriangle class="h-3 w-3 shrink-0" aria-hidden="true" />
            <span>{{ t("shell.notesBreakingBadge") }}</span>
          </span>
        </div>
        <button
          type="button"
          class="st-ver-changelog-cta"
          @click="emit('openChangelog', previewMode)"
        >
          <span>{{ t("shell.viewFullChangelog") }}</span>
          <ArrowRight class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        </button>
      </div>

      <div v-if="previewLoading && !previewSummary" class="st-ver-changelog-state">
        <Loader2 class="h-3.5 w-3.5 animate-spin shrink-0" aria-hidden="true" />
        <span>{{ t("shell.notesLoading") }}</span>
      </div>

      <ul v-else-if="previewSummary && previewSummary.items.length > 0" class="st-ver-changelog-list">
        <li
          v-for="(item, idx) in previewSummary.items"
          :key="`${item.version}:${idx}`"
          class="st-ver-changelog-item"
          :class="{ 'is-breaking': item.group === 'breaking' }"
        >
          <span class="st-ver-changelog-text">
            <ReleaseInlineTokens :tokens="item.tokens" />
          </span>
          <span v-if="showPreviewVersionMeta" class="st-ver-changelog-ver mono">
            {{ formatVersionLabel(item.version) }}
          </span>
        </li>
      </ul>

      <p v-else-if="previewError" class="st-ver-changelog-empty">
        {{ t("shell.notesLoadFailed", { error: previewError }) }}
      </p>

      <p v-else class="st-ver-changelog-empty">
        {{ t("shell.notesEmpty") }}
      </p>
    </section>

    <SelfUpdatePanel
      :open="open"
      :current-version="info?.current ?? null"
      :latest-version="info?.latest ?? null"
      :update-available="Boolean(info?.updateAvailable)"
      :pending-notes="cachedPendingNotes"
      :pending-total="cachedPendingTotal"
      :has-breaking-changes="hasPendingBreaking"
      :repo-url="repoUrl"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @updated="emit('refresh')"
      @refresh="emit('refresh')"
      @open-changelog="emit('openChangelog', 'pending')"
    />

    <div class="st-ver-bento">
      <section class="st-ver-card">
        <div class="st-ver-card-head">
          <div class="st-ver-card-title">
            <span class="st-ver-card-icon is-brand" aria-hidden="true">
              <Package class="h-3.5 w-3.5" />
            </span>
            <span>{{ t("shell.imageDigest") }}</span>
          </div>
          <span
            v-if="digestMatchState === 'match'"
            class="st-ver-mini-badge is-ok"
          >
            {{ t("shell.digestMatched") }}
          </span>
          <span
            v-else-if="digestMatchState === 'diff'"
            class="st-ver-mini-badge is-update"
          >
            {{ t("shell.newImage") }}
          </span>
        </div>

        <div class="st-ver-card-body">
          <div class="st-ver-field">
            <span class="st-ver-field-k">{{ t("shell.imageSource") }}</span>
            <span class="st-ver-code-pill mono" :title="imageRef">{{ imageRef }}</span>
          </div>

          <div class="st-ver-kv-grid">
            <div class="st-ver-kv">
              <span class="st-ver-field-k">{{ t("shell.latestVersion") }}</span>
              <span class="st-ver-field-v mono">{{ latestLabel || (loading ? t("shell.checkingProgress") : "—") }}</span>
            </div>
            <div v-if="checkBasis" class="st-ver-kv">
              <span class="st-ver-field-k">{{ t("shell.checkBasis") }}</span>
              <span class="st-ver-field-v">{{ checkBasisLabel }}</span>
            </div>
          </div>

          <div v-if="info?.localDigest || info?.remoteDigest" class="st-ver-digest-box">
            <div class="st-ver-digest-row" :title="info.localDigest || undefined">
              <span class="st-ver-digest-label">
                <span class="st-ver-digest-dot is-local" aria-hidden="true" />
                {{ t("shell.local") }}
              </span>
              <span class="st-ver-digest-val mono">
                {{ shortDigest(info.localDigest) }}
                <template v-if="info.localDigestSource === 'history'">
                  <span class="st-ver-meta-dim">{{ t("shell.localRecord") }}</span>
                </template>
              </span>
            </div>
            <div class="st-ver-digest-row" :title="info.remoteDigest || undefined">
              <span class="st-ver-digest-label">
                <span
                  class="st-ver-digest-dot"
                  :class="digestMatchState === 'diff' ? 'is-diff' : 'is-remote'"
                  aria-hidden="true"
                />
                {{ t("shell.remote") }}
              </span>
              <span class="st-ver-digest-val mono">{{ shortDigest(info.remoteDigest) }}</span>
            </div>
          </div>
        </div>
      </section>
    </div>

    <div class="st-ver-links">
      <a class="st-ver-link" :href="repoUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-brand" aria-hidden="true"><ExternalLink class="h-3.5 w-3.5" /></span>
        <span>{{ t("shell.gitHubRepository") }}</span>
      </a>
      <a class="st-ver-link" :href="imageUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-ok" aria-hidden="true"><Server class="h-3.5 w-3.5" /></span>
        <span>{{ t("shell.imageRegistry") }}</span>
      </a>
      <a class="st-ver-link" :href="repoStarUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-warn" aria-hidden="true"><Star class="h-3.5 w-3.5" /></span>
        <span>{{ t("shell.starGitHub") }}</span>
      </a>
      <a class="st-ver-link" :href="reportIssueUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-muted" aria-hidden="true"><Bug class="h-3.5 w-3.5" /></span>
        <span>{{ t("shell.reportIssueRedacted") }}</span>
      </a>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("common.close") }}</UiButton>
      <UiButton variant="primary" size="sm" :loading="loading" @click="emit('refresh')">
        <RefreshCw v-if="!loading" class="h-3.5 w-3.5" />
        {{ t("admin.checkUpdates") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-ver-hero {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 14px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}

.st-ver-hero.is-update {
  border-color: color-mix(in srgb, var(--st-brand) 36%, var(--st-line));
}

.st-ver-hero.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 28%, var(--st-line));
}

.st-ver-hero.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 34%, var(--st-line));
}

.st-ver-hero-bg {
  position: absolute;
  inset: 0;
  pointer-events: none;
  background-image:
    radial-gradient(260px 140px at 94% 6%, color-mix(in srgb, var(--st-ink-3) 10%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-ink-3) 16%, transparent) 1px, transparent 1px);
  background-size: 100% 100%, 16px 16px;
  mask-image: linear-gradient(125deg, transparent 22%, rgba(0, 0, 0, 0.55) 100%);
  -webkit-mask-image: linear-gradient(125deg, transparent 22%, rgba(0, 0, 0, 0.55) 100%);
}

.st-ver-hero.is-update .st-ver-hero-bg {
  background-image:
    radial-gradient(300px 160px at 92% 0%, color-mix(in srgb, var(--st-brand) 18%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-brand) 24%, transparent) 1px, transparent 1px);
}

.st-ver-hero.is-ok .st-ver-hero-bg {
  background-image:
    radial-gradient(280px 150px at 92% 0%, color-mix(in srgb, var(--st-ok) 14%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-ok) 22%, transparent) 1px, transparent 1px);
}

.st-ver-hero.is-warn .st-ver-hero-bg {
  background-image:
    radial-gradient(280px 150px at 92% 0%, color-mix(in srgb, var(--st-warn) 16%, transparent), transparent 72%),
    radial-gradient(color-mix(in srgb, var(--st-warn) 22%, transparent) 1px, transparent 1px);
}

.st-ver-hero-top,
.st-ver-hero-meta,
.st-ver-callout {
  position: relative;
  z-index: 1;
}

.st-ver-hero-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.st-ver-hero-brand {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
  flex: 1 1 240px;
}

.st-ver-emblem {
  display: inline-grid;
  place-items: center;
  flex: none;
  width: 50px;
  height: 50px;
  border: 1px solid var(--st-line);
  border-radius: 13px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}

.st-ver-hero-copy {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.st-ver-hero-eyebrow {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  font-weight: 500;
  color: var(--st-ink-3);
  line-height: 1.3;
}

.st-ver-eyebrow-sep {
  opacity: 0.55;
}

.st-ver-version-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st-ver-version-value {
  color: var(--st-ink);
  font-size: 21px;
  font-weight: 700;
  letter-spacing: -0.02em;
  line-height: 1.2;
  font-variant-numeric: tabular-nums;
  word-break: break-all;
}

.st-ver-transition {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border: 1px solid var(--st-brand-line);
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.st-ver-status-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 11px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
}

.st-ver-status-pill.is-update {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-ver-status-pill.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 30%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-ver-status-pill.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 34%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-ver-status-dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: currentColor;
  flex: none;
}

.st-ver-status-pill.is-pulse .st-ver-status-dot {
  animation: st-ver-pulse 1.8s ease-in-out infinite;
}

@keyframes st-ver-pulse {
  0%, 100% { opacity: 1; transform: scale(1); }
  50% { opacity: 0.45; transform: scale(0.84); }
}

.st-ver-hero-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  padding-top: 10px;
  border-top: 1px dashed var(--st-line);
}

.st-ver-meta-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
}

.st-ver-meta-dim {
  color: var(--st-ink-3);
  opacity: 0.85;
}

.st-ver-callout {
  padding: 10px 12px;
  border: 1px solid transparent;
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.5;
}

.st-ver-callout.is-update {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 78%, var(--st-bg));
  color: var(--st-ink-2);
}

.st-ver-callout-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  margin: 0;
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-ver-callout-badge {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 19px;
  padding: 0 7px;
  border: 1px solid var(--st-brand-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
}

.st-ver-callout-badge.is-breaking {
  border-color: color-mix(in srgb, var(--st-warn) 40%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-ver-callout-text {
  margin: 2px 0 0;
  color: var(--st-ink-2);
}

.st-ver-callout.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 34%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-ver-callout.is-muted {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11.5px;
}

.st-ver-changelog-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
  margin-top: 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}

.st-ver-changelog-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-ver-changelog-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
  min-width: 0;
}

.st-ver-changelog-icon {
  color: var(--st-ink-3);
}

.st-ver-changelog-title {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 650;
}

.st-ver-micro-badge {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
}

.st-ver-micro-badge.is-breaking {
  background: color-mix(in srgb, var(--st-warn) 12%, transparent);
  color: var(--st-warn);
}

.st-ver-changelog-cta {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 26px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-brand-text);
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 120ms ease;
}

.st-ver-changelog-cta:hover {
  background: color-mix(in srgb, var(--st-brand) 8%, transparent);
}

.st-ver-changelog-state,
.st-ver-changelog-empty {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12.5px;
  line-height: 1.5;
}

.st-ver-changelog-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.st-ver-changelog-item {
  position: relative;
  padding-left: 13px;
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.st-ver-changelog-item::before {
  content: "";
  position: absolute;
  left: 2px;
  top: 0.64em;
  width: 4.5px;
  height: 4.5px;
  border-radius: 999px;
  background: var(--st-ink-3);
  opacity: 0.58;
}

.st-ver-changelog-item.is-breaking {
  color: var(--st-ink);
}

.st-ver-changelog-item.is-breaking::before {
  background: var(--st-warn);
  opacity: 0.9;
}

.st-ver-changelog-ver {
  margin-left: 6px;
  color: var(--st-ink-3);
  font-size: 11px;
  opacity: 0.72;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}

@media (max-width: 639px) {
  .st-ver-changelog-cta {
    min-height: 34px;
    padding: 0 10px;
  }
}

.st-ver-bento {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 10px;
  margin-top: 12px;
}

.st-ver-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  padding: 13px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}

.st-ver-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}

.st-ver-card-title {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
}

.st-ver-card-icon {
  display: inline-grid;
  place-items: center;
  flex: none;
  width: 24px;
  height: 24px;
  border-radius: 7px;
}

.st-ver-card-icon.is-brand {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-ver-mini-badge {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  min-height: 20px;
  padding: 2px 7px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.25;
  white-space: normal;
  overflow-wrap: anywhere;
  word-break: break-word;
}

.st-ver-mini-badge.is-ok {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-ver-mini-badge.is-update {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-ver-card-body {
  display: flex;
  flex-direction: column;
  gap: 9px;
  flex: 1;
  min-width: 0;
}

.st-ver-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.st-ver-field-k {
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.3;
}

.st-ver-field-v {
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 500;
  line-height: 1.4;
  word-break: break-word;
}

.st-ver-code-pill {
  display: block;
  padding: 5px 8px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.35;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-ver-kv-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.st-ver-kv {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.st-ver-digest-box {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 7px 9px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
}

.st-ver-digest-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 11px;
  line-height: 1.35;
  min-width: 0;
}

.st-ver-digest-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--st-ink-3);
  flex: none;
}

.st-ver-digest-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--st-ink-3);
}

.st-ver-digest-dot.is-local {
  background: var(--st-ink-3);
}

.st-ver-digest-dot.is-remote {
  background: var(--st-ok);
}

.st-ver-digest-dot.is-diff {
  background: var(--st-brand);
}

.st-ver-digest-val {
  min-width: 0;
  color: var(--st-ink-2);
  text-align: right;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-ver-pill-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 30px;
  padding: 0 11px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 500;
  text-decoration: none;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}

.st-ver-pill-btn.is-accent {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-ver-pill-btn.is-ghost {
  border-color: transparent;
  background: var(--st-bg-soft);
}

@media (hover: hover) and (pointer: fine) {
  .st-ver-pill-btn:hover {
    border-color: var(--st-line-2);
    color: var(--st-ink);
  }
  .st-ver-pill-btn.is-accent:hover {
    border-color: var(--st-brand);
  }
}

.st-ver-links {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  margin-top: 12px;
}

.st-ver-link {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  min-height: 44px;
  padding: 7px 9px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 500;
  text-decoration: none;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}

.st-ver-link:focus-visible {
  border-color: var(--st-brand-line);
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

@media (hover: hover) and (pointer: fine) {
  .st-ver-link:hover {
    border-color: var(--st-brand-line);
    background: var(--st-bg-soft);
    color: var(--st-ink);
    box-shadow: var(--st-shadow-1);
  }
}

.st-ver-link-icon {
  display: inline-grid;
  place-items: center;
  flex: none;
  width: 26px;
  height: 26px;
  border-radius: 7px;
}

.st-ver-link-icon.is-brand {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-ver-link-icon.is-ok {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-ver-link-icon.is-warn {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-ver-link-icon.is-muted {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}

.st-ver-link span:last-child {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

@media (prefers-reduced-motion: reduce) {
  .st-ver-status-pill.is-pulse .st-ver-status-dot {
    animation: none;
  }
  .st-ver-pill-btn,
  .st-ver-link {
    transition: none;
  }
}

@media (max-width: 680px) {
  .st-ver-links {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 639px) {
  .st-ver-hero {
    padding: 13px;
  }
  .st-ver-emblem {
    width: 44px;
    height: 44px;
  }
  .st-ver-version-value {
    font-size: 18px;
  }
  .st-ver-bento {
    grid-template-columns: minmax(0, 1fr);
  }
  .st-ver-pill-btn {
    min-height: 34px;
    padding: 0 13px;
  }
}

@media (max-width: 380px) {
  .st-ver-links {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
