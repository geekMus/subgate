<script setup lang="ts">
import { locale, t } from "@shared/i18n";
import type { VersionCheckResponse } from "@shared/types";
import {
  ArrowRight,
  Bug,
  CheckCircle2,
  Clock,
  Cpu,
  ExternalLink,
  GitCommitHorizontal,
  Package,
  RefreshCw,
  Server,
  Star,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { branding } from "../branding";
import { useStarStatus } from "../composables/useStarStatus";
import { formatTime } from "../format";
import { formatVersionLabel } from "../project";
import { onStarAvatarError, starAvatarSrc } from "../starAvatar";
import SelfUpdatePanel from "./SelfUpdatePanel.vue";
import StarVerifyDialog from "./StarVerifyDialog.vue";
import BrandMark from "./ui/BrandMark.vue";
import CodeViewer from "./ui/CodeViewer.vue";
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
  openStarSettings: [];
  openNetwork: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { starStatus, loadStarStatus } = useStarStatus();
const verifyOpen = ref(false);
const notesExpanded = ref(false);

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
      ? t("镜像摘要比对（按镜像标签）")
      : t("镜像摘要比对");
  }
  if (checkBasis.value === "tag") return t("版本号比对（回退）");
  if (checkBasis.value === "unknown") return t("无法判定");
  return "—";
});

const status = computed(() => {
  if (props.loading && !props.info) return { label: t("检查中"), className: "", tone: "idle", dot: true, pulse: true };
  if (!props.info) return { label: t("尚未检查"), className: "", tone: "idle", dot: false, pulse: false };
  if (props.info.error) return { label: t("检查失败"), className: "st-pill--warn", tone: "warn", dot: true, pulse: false };
  if (props.info.checkBasis === "unknown") return { label: t("状态未知"), className: "st-pill--warn", tone: "warn", dot: true, pulse: false };
  if (props.info.updateAvailable) {
    return {
      label: props.info.checkBasis === "digest" ? t("发现镜像更新") : t("发现新版本"),
      className: "st-pill--accent",
      tone: "update",
      dot: true,
      pulse: true,
    };
  }
  return { label: t("已是最新"), className: "st-pill--ok", tone: "ok", dot: false, pulse: false };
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

const starSession = computed(() => starStatus.value?.session ?? null);
const starVerified = computed(() => {
  const session = starSession.value;
  return Boolean(session && (session.starred || session.ownerExempt));
});
const starStateLabel = computed(() => {
  const session = starSession.value;
  if (!session) return t("未验证");
  if (session.ownerExempt || session.starred) return t("已 Star");
  return t("尚未 Star");
});
const starStateClass = computed(() => {
  const session = starSession.value;
  if (!session) return "";
  if (session.ownerExempt || session.starred) return "st-pill--ok";
  return "st-pill--warn";
});

const repoUrl = computed(() => props.info?.repoUrl || REPO_URL);
const repoSlug = computed(() => starStatus.value?.repo || "geekMus/subgate");
const repoStarUrl = computed(() => `https://github.com/${repoSlug.value}`);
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
    `- GitHub Star verified: ${starVerified.value ? "yes" : "no"}`,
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

function handleVerified() {
  void loadStarStatus();
}

function handleOpenNetwork() {
  verifyOpen.value = false;
  emit("openNetwork");
}

watch(
  () => props.open,
  (open) => {
    if (open) void loadStarStatus();
  },
  { immediate: true },
);
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('版本信息')"
    :description="t('查看当前版本、检查更新与仓库地址')"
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
              <span>{{ t("当前版本") }}</span>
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
          <span>{{ info?.checkedAt ? formatTime(info.checkedAt) : t("尚未检查") }}</span>
        </span>
      </div>

      <div v-if="info?.updateAvailable" class="st-ver-callout is-update">
        <p class="st-ver-callout-title">
          {{ info.checkBasis === "digest" ? t("发现镜像更新") : t("发现新版本") }}
          <span v-if="info.checkBasis !== 'digest' && latestLabel" class="mono">{{ latestLabel }}</span>
        </p>
        <p class="st-ver-callout-text">
          {{
            info.checkBasis === "digest"
              ? t("当前运行镜像摘要与远端镜像 {ref} 不一致，可以拉取最新镜像并重建容器。", { ref: imageRef })
              : t("当前版本落后于最新发布版本，可以拉取 {image} 的最新镜像并重建容器。", { image: imageName })
          }}
        </p>
      </div>
      <div v-else-if="info?.error" class="st-ver-callout is-warn">
        {{ t("无法检查更新：{error}", { error: info.error }) }}
      </div>
      <div v-if="!info?.error && info?.fallbackReason" class="st-ver-callout is-muted">
        {{ t("无法比对镜像摘要，已改用版本号检查：{reason}", { reason: info.fallbackReason }) }}
      </div>
    </div>

    <div v-if="info?.releaseNotes" class="st-version-notes-wrap">
      <CodeViewer
        :code="info.releaseNotes"
        language="changelog"
        :title="info.releaseTitle || t('更新说明')"
        :show-line-numbers="false"
        hide-count
        wrap-default
        height-mode="capped"
        :max-height="notesExpanded ? '420px' : '200px'"
        @copied="emit('notify', t('已复制到剪贴板'), 'ok')"
        @copy-error="emit('notify', t('复制失败，请手动复制'), 'err')"
      >
        <template #head-actions>
          <button
            type="button"
            class="st-version-notes-toggle"
            @click="notesExpanded = !notesExpanded"
          >
            {{ notesExpanded ? t("收起") : t("展开") }}
          </button>
          <a
            v-if="info.releaseUrl"
            :href="info.releaseUrl"
            target="_blank"
            rel="noopener noreferrer"
            class="st-version-notes-link"
          >
            {{ t("完整说明") }}
            <ExternalLink class="h-3 w-3" />
          </a>
        </template>
      </CodeViewer>
    </div>

    <SelfUpdatePanel
      :open="open"
      :current-version="info?.current ?? null"
      :latest-version="info?.latest ?? null"
      :update-available="Boolean(info?.updateAvailable)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @updated="emit('refresh')"
      @refresh="emit('refresh')"
    />

    <div class="st-ver-bento">
      <section class="st-ver-card">
        <div class="st-ver-card-head">
          <div class="st-ver-card-title">
            <span class="st-ver-card-icon is-brand" aria-hidden="true">
              <Package class="h-3.5 w-3.5" />
            </span>
            <span>{{ t("镜像与校验") }}</span>
          </div>
          <span
            v-if="digestMatchState === 'match'"
            class="st-ver-mini-badge is-ok"
          >
            {{ t("摘要一致") }}
          </span>
          <span
            v-else-if="digestMatchState === 'diff'"
            class="st-ver-mini-badge is-update"
          >
            {{ t("有新镜像") }}
          </span>
        </div>

        <div class="st-ver-card-body">
          <div class="st-ver-field">
            <span class="st-ver-field-k">{{ t("镜像来源") }}</span>
            <span class="st-ver-code-pill mono" :title="imageRef">{{ imageRef }}</span>
          </div>

          <div class="st-ver-kv-grid">
            <div class="st-ver-kv">
              <span class="st-ver-field-k">{{ t("最新版本") }}</span>
              <span class="st-ver-field-v mono">{{ latestLabel || (loading ? t("检查中...") : "—") }}</span>
            </div>
            <div v-if="checkBasis" class="st-ver-kv">
              <span class="st-ver-field-k">{{ t("检测依据") }}</span>
              <span class="st-ver-field-v">{{ checkBasisLabel }}</span>
            </div>
          </div>

          <div v-if="info?.localDigest || info?.remoteDigest" class="st-ver-digest-box">
            <div class="st-ver-digest-row" :title="info.localDigest || undefined">
              <span class="st-ver-digest-label">
                <span class="st-ver-digest-dot is-local" aria-hidden="true" />
                {{ t("本地") }}
              </span>
              <span class="st-ver-digest-val mono">
                {{ shortDigest(info.localDigest) }}
                <template v-if="info.localDigestSource === 'history'">
                  <span class="st-ver-meta-dim">{{ t("（来自本地记录）") }}</span>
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
                {{ t("远端") }}
              </span>
              <span class="st-ver-digest-val mono">{{ shortDigest(info.remoteDigest) }}</span>
            </div>
          </div>
        </div>
      </section>

      <section class="st-ver-card">
        <div class="st-ver-card-head">
          <div class="st-ver-card-title">
            <span class="st-ver-card-icon is-star" aria-hidden="true">
              <Star class="h-3.5 w-3.5" />
            </span>
            <span>{{ t("GitHub Star 认证") }}</span>
          </div>
          <span class="st-pill" :class="starStateClass">
            {{ starStateLabel }}
          </span>
        </div>

        <div class="st-ver-card-body st-ver-star-body">
          <div v-if="starSession" class="st-ver-star-profile">
            <img
              v-if="starSession.avatarUrl"
              :src="starAvatarSrc(starSession.login, starSession.avatarUrl)"
              :alt="starSession.login"
              class="st-ver-star-avatar"
              referrerpolicy="no-referrer"
              @error="onStarAvatarError($event, starSession.login)"
            />
            <div v-else class="st-ver-star-avatar is-placeholder" aria-hidden="true">
              <Star class="h-4 w-4" />
            </div>
            <div class="st-ver-star-info">
              <span v-if="starSession.login" class="st-ver-star-login mono">@{{ starSession.login }}</span>
              <span v-if="starSession.verifiedAt" class="st-ver-star-time">
                {{ t("上次核验：{time}", { time: formatTime(starSession.verifiedAt) }) }}
              </span>
            </div>
          </div>
          <p v-else class="st-ver-star-empty">
            {{ t("零权限授权，仅核验公开账号与 Star 状态。") }}
          </p>

          <div class="st-ver-star-actions">
            <a
              v-if="starSession && !starVerified"
              :href="repoStarUrl"
              target="_blank"
              rel="noopener noreferrer"
              class="st-ver-pill-btn is-accent"
            >
              <Star class="h-3 w-3" aria-hidden="true" />
              {{ t("去仓库点亮 Star") }}
            </a>
            <button
              type="button"
              class="st-ver-pill-btn"
              :class="{ 'is-accent': !starVerified && !starSession }"
              @click="verifyOpen = true"
            >
              {{ starVerified ? t("重新验证") : t("前往验证") }}
            </button>
            <button type="button" class="st-ver-pill-btn is-ghost" @click="emit('openStarSettings')">
              {{ t("设置") }}
            </button>
          </div>
        </div>
      </section>
    </div>

    <div class="st-ver-links">
      <a class="st-ver-link" :href="repoUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-brand" aria-hidden="true"><ExternalLink class="h-3.5 w-3.5" /></span>
        <span>{{ t("GitHub 仓库") }}</span>
      </a>
      <a class="st-ver-link" :href="imageUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-ok" aria-hidden="true"><Server class="h-3.5 w-3.5" /></span>
        <span>{{ t("镜像仓库") }}</span>
      </a>
      <a class="st-ver-link" :href="repoStarUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-warn" aria-hidden="true"><Star class="h-3.5 w-3.5" /></span>
        <span>{{ t("去仓库点亮 Star") }}</span>
      </a>
      <a class="st-ver-link" :href="reportIssueUrl" target="_blank" rel="noopener noreferrer">
        <span class="st-ver-link-icon is-muted" aria-hidden="true"><Bug class="h-3.5 w-3.5" /></span>
        <span>{{ t("反馈问题（已脱敏）") }}</span>
      </a>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
      <UiButton variant="primary" size="sm" :loading="loading" @click="emit('refresh')">
        <RefreshCw v-if="!loading" class="h-3.5 w-3.5" />
        {{ t("检查更新") }}
      </UiButton>
    </template>
  </UiDialog>

  <UiDialog
    :open="verifyOpen"
    :title="t('GitHub Star 验证')"
    :description="t('通过 GitHub 设备验证码进行零权限验证')"
    size="sm"
    @update:open="verifyOpen = $event"
  >
    <StarVerifyDialog
      v-if="verifyOpen"
      :repo="repoSlug"
      @verified="handleVerified"
      @close="verifyOpen = false"
      @open-network="handleOpenNetwork"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />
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
  margin: 0;
  color: var(--st-brand-text);
  font-weight: 600;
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

.st-version-notes-wrap {
  margin-top: 12px;
}

.st-version-notes-toggle {
  display: inline-flex;
  align-items: center;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
}

.st-version-notes-toggle:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-version-notes-link {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 24px;
  padding: 0 6px;
  font-size: 11px;
  color: var(--st-brand-text);
  text-decoration: none;
  white-space: nowrap;
}

.st-version-notes-link:hover {
  text-decoration: underline;
}

.st-ver-bento {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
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

.st-ver-card-icon.is-star {
  background: var(--st-warn-soft);
  color: var(--st-warn);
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

.st-ver-star-body {
  justify-content: space-between;
}

.st-ver-star-profile {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.st-ver-star-avatar {
  width: 34px;
  height: 34px;
  flex: none;
  border-radius: 999px;
  border: 2px solid var(--st-bg);
  box-shadow: 0 0 0 1px var(--st-line-2);
  object-fit: cover;
}

.st-ver-star-avatar.is-placeholder {
  display: inline-grid;
  place-items: center;
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-ver-star-info {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.st-ver-star-login {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-ver-star-time {
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.3;
}

.st-ver-star-empty {
  margin: 0;
  padding: 8px 10px;
  border: 1px dashed var(--st-line-2);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
}

.st-ver-star-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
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
