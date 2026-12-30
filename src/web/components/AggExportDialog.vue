<script setup lang="ts">
import { isCustomProtocolUrl, watchClientImportFallback } from "@shared/clientImport";
import { t } from "@shared/i18n";
import { buildAbsolutePublicUrl, normalizeBaseUrl } from "@shared/urlScheme";
import { isInternalRuleUrl, sameRuleConfigUrl } from "@shared/remoteConfig";
import type { AggOutputFormat, AggProfileView, RemoteConfigItem } from "@shared/types";
import {
  Check,
  Copy,
  ExternalLink,
  Globe,
  KeyRound,
  Link2,
  QrCode,
  RotateCcw,
  Share2,
  Smartphone,
  Sparkles,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { buildAggExportPath, isRawAggFormat, ruleExportOptions, splitAggSubscriptionUrl } from "../utils/aggUrl";
import { generateQrSvg } from "@shared/qrcode";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";
import RuleConfigSelect from "./RuleConfigSelect.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    profile: AggProfileView | null;
    publicBaseUrl: string;
    publicConvertEnabled: boolean;
    remoteConfigs: RemoteConfigItem[];
  }>(),
  {
    publicBaseUrl: "",
    publicConvertEnabled: false,
    remoteConfigs: () => [],
  },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  notify: [msg: string, tone?: "ok" | "err" | "warn"];
  changed: [];
  updated: [profile: AggProfileView];
  openPublicSettings: [section?: "services" | "shortlink" | "base-url"];
}>();

const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

const selectedFormat = ref("auto");
const rawFormat = computed(() => isRawAggFormat(selectedFormat.value));
const ruleFormat = computed(() => ruleExportOptions.find((opt) => opt.value === selectedFormat.value));
const selectedRule = ref("");
const resetTokenOpen = ref(false);
const resettingToken = ref(false);

const normalizedBaseUrl = computed(() => normalizeBaseUrl(props.publicBaseUrl));
const hasPublicBase = computed(() => Boolean(normalizedBaseUrl.value));

interface ExportOption {
  value: AggOutputFormat;
  label: string;
  desc: string;
  recommended?: boolean;
}

const exportOptions = computed<ExportOption[]>(() => [
  {
    value: "auto",
    label: t("common.autoDetectClient"),
    desc: t("profiles.autoAdaptsClashSingBoxShadowrocket"),
    recommended: true,
  },
  {
    value: "clash",
    label: "Clash / Mihomo",
    desc: "Verge · Stash · FlClash",
  },
  {
    value: "singbox",
    label: "Sing-Box",
    desc: "Hiddify · Karing · SFI / SFA",
  },
  {
    value: "base64",
    label: t("profiles.shadowrocketV2ray"),
    desc: t("profiles.shadowrocketV2rayNBase64"),
  },
  {
    value: "uri",
    label: t("profiles.plainNodeUris"),
    desc: t("profiles.plainTextUriList"),
  },
]);

const ruleError = computed(() => {
  if (rawFormat.value || !props.publicConvertEnabled) return "";
  const raw = selectedRule.value.trim();
  if (!raw) return "";
  if (/\s/.test(raw)) return t("profiles.ruleUrlMustNotContainWhitespace");
  if (isInternalRuleUrl(raw)) return "";
  try {
    const parsed = new URL(raw);
    if ((parsed.protocol === "http:" || parsed.protocol === "https:") && parsed.hostname) {
      return "";
    }
  } catch {
    // fall through to validation error
  }
  return t("profiles.selectRoutingRuleEnterValidHttp");
});

const hasRule = computed(() => props.publicConvertEnabled && !rawFormat.value && !!selectedRule.value.trim() && !ruleError.value);

const activeUrl = computed(() => {
  const p = props.profile;
  if (!p || !hasPublicBase.value || ruleError.value) return "";
  const path = buildAggExportPath(
    p.link, selectedFormat.value, hasRule.value ? selectedRule.value.trim() : "", (p.ruleConfigUrl ?? "").trim(),
  );
  return path ? buildAbsolutePublicUrl(path, normalizedBaseUrl.value) : "";
});

const displayUrl = computed(() => activeUrl.value);
const displayUrlParts = computed(() => splitAggSubscriptionUrl(displayUrl.value));

const outputBadgeLabel = computed(() => {
  if (ruleFormat.value) return ruleFormat.value.label;
  if (hasRule.value) return t("admin.ruleConvert");
  if (selectedFormat.value === "auto") return t("admin.autoDetect");
  return exportOptions.value.find((opt) => opt.value === selectedFormat.value)?.label ?? "";
});

const qrData = computed(() => {
  if (!hasPublicBase.value || !displayUrl.value) return null;
  return generateQrSvg(displayUrl.value);
});

function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]!);
  return btoa(binary);
}

const importLinks = computed(() => {
  if (!hasPublicBase.value || !props.profile || !displayUrl.value) return null;
  const name = props.profile.name;
  const targetUrl = displayUrl.value;
  return {
    clash: `clash://install-config?url=${encodeURIComponent(targetUrl)}&name=${encodeURIComponent(name)}`,
    shadowrocket: `sub://${utf8ToBase64(targetUrl)}#${encodeURIComponent(name)}`,
    singbox: `sing-box://import-remote-profile?url=${encodeURIComponent(targetUrl)}#${encodeURIComponent(name)}`,
    open: targetUrl,
  };
});

function initRuleSelection(profile: AggProfileView | null) {
  const rule = (profile?.ruleConfigUrl ?? "").trim();
  selectedRule.value = rule || (props.remoteConfigs[0]?.url ?? "");
}

watch(
  () => [props.open, props.profile?.id] as const,
  ([open]) => {
    if (!open) return;
    selectedFormat.value = "auto";
    initRuleSelection(props.profile);
    clearCopyFeedback();
  },
);

async function copyText(text: string, key: string, msg: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", msg, "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

let cancelImportWatch: (() => void) | null = null;

function clearImportFallback() {
  cancelImportWatch?.();
  cancelImportWatch = null;
}

function handleClientImportClick(event: MouseEvent, label: string, href: string) {
  if (
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey ||
    event.button !== 0 ||
    !isCustomProtocolUrl(href)
  ) {
    return;
  }
  clearImportFallback();
  cancelImportWatch = watchClientImportFallback(() => {
    cancelImportWatch = null;
    emit(
      "notify",
      t("common.clientLaunchFailed", {
        client: label,
      }),
      "warn",
    );
  });
}

watch(
  () => [props.open, displayUrl.value] as const,
  () => {
    clearImportFallback();
  },
);

onBeforeUnmount(clearImportFallback);

async function confirmResetToken() {
  const profile = props.profile;
  if (!profile || resettingToken.value) return;
  resettingToken.value = true;
  try {
    const updated = await api.resetAggProfileToken(profile.id);
    resetTokenOpen.value = false;
    emit("updated", updated);
    emit("changed");
    emit("notify", t("admin.idReset"), "ok");
  } catch (err) {
    emit(
      "notify",
      t("profiles.failedResetSubscriptionIdReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    resettingToken.value = false;
  }
}

// A closed Element Plus select still consumes Escape on its read-only input.
function onFormatEscape(event: KeyboardEvent) {
  if (event.isComposing || !(event.target instanceof HTMLInputElement)) return;
  if (!event.target.readOnly || event.target.getAttribute("aria-expanded") !== "false") return;
  event.preventDefault();
  event.stopPropagation();
  emit("update:open", false);
}

function goConfigureBaseUrl() {
  emit("update:open", false);
  emit("openPublicSettings", "base-url");
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="profile ? t('profiles.exportName', { name: profile.name }) : t('profiles.export')"
    :description="t('profiles.autoDetectClientsApplyCustomRouting')"
    size="lg"
    @update:open="emit('update:open', $event)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--blue" aria-hidden="true">
        <Share2 class="h-4 w-4" />
      </span>
    </template>

    <div v-if="profile" class="st-exp-body" @keydown.esc.capture="onFormatEscape">
      <div v-if="!hasPublicBase" class="st-exp-token-bar">
        <div class="st-exp-token-meta">
          <span class="st-exp-token-label">
            <KeyRound class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            {{ t("admin.subscriptionId") }}
          </span>
          <code class="mono st-exp-token-value">{{ profile.token }}</code>
        </div>
        <div class="st-exp-token-actions">
          <UiButton
            variant="quiet"
            size="sm"
            @click="copyText(profile.token, 'exp:token', t('admin.subscriptionIdCopied'))"
          >
            <Check v-if="isCopied('exp:token')" class="h-3.5 w-3.5 text-ok" />
            <Copy v-else class="h-3.5 w-3.5" />
            {{ isCopied("exp:token") ? t("common.copied") : t("admin.copyId") }}
          </UiButton>
          <UiButton
            variant="danger-quiet"
            size="sm"
            @click="resetTokenOpen = true"
          >
            <RotateCcw class="h-3.5 w-3.5" />
            {{ t("admin.resetId") }}
          </UiButton>
        </div>
      </div>

      <div v-if="!hasPublicBase" class="st-exp-setup-gate" role="status">
        <span class="st-exp-setup-icon" aria-hidden="true">
          <Globe class="h-5 w-5" />
        </span>
        <h3 class="text-sm font-semibold text-ink">{{ t("admin.configurePublicBaseUrlFirst") }}</h3>
        <p class="max-w-md text-xs leading-relaxed text-ink-2">
          {{ t("profiles.setSitePublicBaseUrlE") }}
        </p>
        <UiButton variant="primary" size="sm" @click="goConfigureBaseUrl">
          {{ t("profiles.configurePublicBaseUrl") }}
        </UiButton>
      </div>

      <template v-else>
        <!-- Format selector cards -->
        <div class="st-exp-section">
          <p class="st-exp-label">{{ t("profiles.chooseClientFormat") }}</p>
          <div class="st-exp-formats" role="radiogroup" :aria-label="t('profiles.chooseClientFormat')">
            <button
              v-for="opt in exportOptions"
              :key="opt.value"
              type="button"
              role="radio"
              :aria-checked="selectedFormat === opt.value"
              class="st-exp-format-card"
              :class="{ 'is-active': selectedFormat === opt.value, 'is-featured': opt.recommended }"
              @click="selectedFormat = opt.value"
            >
              <div class="flex items-center gap-1.5">
                <Sparkles v-if="opt.recommended" class="h-3.5 w-3.5 shrink-0 text-brand-text" />
                <span class="truncate font-semibold text-ink">{{ opt.label }}</span>
                <span v-if="opt.recommended" class="st-exp-badge">{{ t("common.recommended") }}</span>
              </div>
              <p class="mt-0.5 truncate text-[11px] text-ink-3">{{ opt.desc }}</p>
            </button>
          </div>
          <UiSelect
            v-if="publicConvertEnabled"
            :model-value="ruleFormat?.value ?? ''"
            :options="ruleExportOptions"
            :placeholder="t('profiles.moreRuleFormats')"
            :aria-label="t('profiles.moreRuleFormats')"
            @update:model-value="selectedFormat = $event"
          />
        </div>

        <p v-if="rawFormat" class="st-hint" role="status">{{ t("profiles.nodesOnlyHint") }}</p>
        <div v-else-if="publicConvertEnabled" class="st-exp-section">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-exp-label">{{ t("common.routingRules") }}</p>
            <span
              class="text-[11px]"
              :class="
                !hasRule
                  ? 'text-warn'
                  : profile.ruleConfigUrl && sameRuleConfigUrl(selectedRule, profile.ruleConfigUrl)
                    ? 'text-ink-3'
                    : 'text-brand-text'
              "
            >
              {{
                !hasRule
                  ? (ruleError ? t("profiles.routingPending") : ruleFormat ? t("profiles.noCustomRule") : t("statistics.directAggregate"))
                  : profile.ruleConfigUrl && sameRuleConfigUrl(selectedRule, profile.ruleConfigUrl)
                    ? t("profiles.usingGroupDefaultRule")
                    : t("profiles.customExportRule")
              }}
            </span>
          </div>
          <div class="flex items-center gap-2">
            <div class="min-w-0 flex-1">
              <RuleConfigSelect
                v-model="selectedRule"
                :items="remoteConfigs"
                :placeholder="t('common.selectEnterRuleUrl')"
                :aria-label="t('common.routingRules')"
              />
            </div>
            <UiButton v-if="selectedRule" @click="selectedRule = ''">
              {{ t("profiles.skipRule") }}
            </UiButton>
          </div>
          <p v-if="ruleError" class="st-field-error !mt-0 !text-[11px] !leading-[1.5]" role="alert">{{ ruleError }}</p>
          <p v-else-if="hasRule" class="text-[11px] leading-[1.5] text-ink-3">
            {{ t("profiles.anonymousRoutingHint") }}
          </p>
        </div>

        <!-- Unified hero subscription endpoint & ID card -->
        <div class="st-exp-output">
          <div class="st-exp-output-head">
            <div class="flex flex-wrap items-center gap-2">
              <span class="st-head-icon st-head-icon--blue st-exp-output-icon" aria-hidden="true">
                <Link2 class="h-3.5 w-3.5" />
              </span>
              <span class="text-xs font-semibold text-ink">{{ t("common.subscriptionUrl") }}</span>
              <span class="st-exp-badge">{{ outputBadgeLabel }}</span>
            </div>
            <span
              v-if="displayUrl"
              class="st-pill st-pill--ok st-pill--dot st-pill--compact"
            >
              {{ t("profiles.readyImport") }}
            </span>
            <span
              v-else
              class="st-pill st-pill--warn st-pill--dot st-pill--compact"
            >
              {{ t("profiles.routingRuleRequired") }}
            </span>
          </div>
          <div class="st-exp-output-row">
            <output v-if="displayUrlParts" class="mono st-exp-output-value"><span v-if="displayUrlParts.origin" class="st-agg-url-origin">{{ displayUrlParts.origin }}</span><span class="st-agg-url-prefix">{{ displayUrlParts.prefix }}</span><span class="st-agg-url-token">{{ displayUrlParts.token }}</span><span v-if="displayUrlParts.query" class="st-agg-url-query">{{ displayUrlParts.query }}</span></output>
            <output v-else class="mono st-exp-output-value">{{ displayUrl || "—" }}</output>
            <UiButton
              variant="primary"
              size="sm"
              class="st-exp-output-copy shrink-0"
              :disabled="!displayUrl"
              @click="copyText(displayUrl, 'exp:active', t('common.subscriptionUrlCopied'))"
            >
              <Check v-if="isCopied('exp:active')" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("exp:active") ? t("common.copied") : t("common.copyLink") }}
            </UiButton>
          </div>
          <div class="st-exp-id-strip">
            <div class="st-exp-id-meta">
              <span class="st-exp-token-label">
                <KeyRound class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                {{ t("admin.subscriptionId") }}
              </span>
              <code class="mono st-exp-token-value">{{ profile.token }}</code>
            </div>
            <div class="st-exp-token-actions">
              <UiButton
                variant="quiet"
                size="sm"
                @click="copyText(profile.token, 'exp:token', t('admin.subscriptionIdCopied'))"
              >
                <Check v-if="isCopied('exp:token')" class="h-3.5 w-3.5 text-ok" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied("exp:token") ? t("common.copied") : t("admin.copyId") }}
              </UiButton>
              <UiButton
                variant="danger-quiet"
                size="sm"
                @click="resetTokenOpen = true"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                {{ t("admin.resetId") }}
              </UiButton>
            </div>
          </div>
        </div>

        <!-- One-click import & QR code (always mounted to prevent layout shift) -->
        <div class="st-exp-quick" :class="{ 'is-disabled': !importLinks }">
          <div class="min-w-0 flex-1 space-y-2.5">
            <div class="flex items-center gap-1.5">
              <Smartphone class="h-3.5 w-3.5 text-ink-3" />
              <span class="text-xs font-semibold text-ink">{{ t("common.oneClickImport") }}</span>
            </div>
            <div class="grid grid-cols-2 gap-2">
              <template v-if="importLinks">
                <a
                  v-if="['auto', 'clash', 'clashr'].includes(selectedFormat)"
                  :href="importLinks.clash"
                  class="st-exp-import-btn"
                  @click="handleClientImportClick($event, 'Clash / Verge', importLinks.clash)"
                >
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>Clash / Verge</span>
                </a>
                <a
                  v-if="selectedFormat === 'auto' || rawFormat"
                  :href="importLinks.shadowrocket"
                  class="st-exp-import-btn"
                  @click="handleClientImportClick($event, 'Shadowrocket', importLinks.shadowrocket)"
                >
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>Shadowrocket</span>
                </a>
                <a
                  v-if="['auto', 'singbox'].includes(selectedFormat)"
                  :href="importLinks.singbox"
                  class="st-exp-import-btn"
                  @click="handleClientImportClick($event, 'Sing-Box', importLinks.singbox)"
                >
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>Sing-Box</span>
                </a>
                <a :href="importLinks.open" target="_blank" rel="noopener noreferrer" class="st-exp-import-btn">
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>{{ t("common.openBrowser") }}</span>
                </a>
              </template>
              <template v-else>
                <button type="button" disabled class="st-exp-import-btn is-disabled">
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>Clash / Verge</span>
                </button>
                <button type="button" disabled class="st-exp-import-btn is-disabled">
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>Shadowrocket</span>
                </button>
                <button type="button" disabled class="st-exp-import-btn is-disabled">
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>Sing-Box</span>
                </button>
                <button type="button" disabled class="st-exp-import-btn is-disabled">
                  <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                  <span>{{ t("common.openBrowser") }}</span>
                </button>
              </template>
            </div>
            <p class="text-[11px] leading-relaxed text-ink-3">
              {{ t("profiles.aggregateLinksAlreadyIsolateSourceUrls") }}
            </p>
          </div>

          <div v-if="qrData" class="st-exp-qr-box">
            <div class="st-exp-qr-frame">
              <svg
                :viewBox="`0 0 ${qrData.size} ${qrData.size}`"
                class="st-exp-qr-svg"
                shape-rendering="crispEdges"
                role="img"
                :aria-label="t('common.subscriptionQrCode')"
              >
                <rect width="100%" height="100%" fill="#ffffff" />
                <path :d="qrData.path" fill="#0b1220" />
              </svg>
            </div>
            <div class="st-exp-qr-caption">
              <span class="text-xs font-semibold text-ink">{{ t("common.scanSubscribe") }}</span>
              <span class="st-exp-qr-sub">{{ t("profiles.scanClientImport") }}</span>
            </div>
          </div>
          <div v-else class="st-exp-qr-box is-placeholder" aria-hidden="true">
            <div class="st-exp-qr-placeholder">
              <QrCode class="h-7 w-7 text-ink-3" />
            </div>
            <div class="st-exp-qr-caption">
              <span class="text-xs font-semibold text-ink-2">{{ t("profiles.routingRuleRequired") }}</span>
            </div>
          </div>
        </div>
      </template>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("common.close") }}</UiButton>
    </template>
  </UiDialog>

  <ConfirmDialog
    :open="resetTokenOpen"
    :title="t('profiles.resetSubscriptionId')"
    :message="profile ? t('profiles.resetLinkWarning', { name: profile.name }) : ''"
    :confirm-label="t('common.confirmReset')"
    :loading="resettingToken"
    @update:open="(val) => !val && (resetTokenOpen = false)"
    @confirm="confirmResetToken"
  />
</template>

<style scoped>
.st-exp-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.st-exp-setup-gate {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding: 28px 20px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
  text-align: center;
}
.st-exp-setup-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-exp-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-exp-label {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 600;
}
.st-exp-formats {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
@media (min-width: 640px) {
  .st-exp-formats {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .st-exp-format-card.is-featured {
    grid-column: span 2;
  }
}
.st-exp-format-card {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  min-width: 0;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  text-align: left;
  font-size: 12.5px;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-exp-format-card:hover {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
  }
}
.st-exp-format-card.is-active {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 65%, var(--st-bg));
  box-shadow: 0 0 0 1px var(--st-brand-line);
}
.st-exp-badge {
  display: inline-flex;
  flex: none;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
}
.st-exp-output {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 13px 14px;
  overflow: hidden;
  border: 1px solid var(--st-brand-line);
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-brand-soft) 28%, var(--st-bg));
  box-shadow: var(--st-shadow-1);
}
.st-exp-output::before {
  content: "";
  position: absolute;
  inset: 0;
  pointer-events: none;
  background: radial-gradient(
    220px 100px at 98% 0%,
    color-mix(in srgb, var(--st-brand) 14%, transparent),
    transparent 74%
  );
}
.st-exp-output > * {
  position: relative;
  z-index: 1;
}
.st-exp-output-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
}
.st-exp-output-icon {
  width: 24px;
  height: 24px;
  border-radius: 7px;
}
.st-exp-output-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 8px 8px 12px;
  border: 1px solid var(--st-line);
  border-left: 3px solid var(--st-brand);
  border-radius: 9px;
  background: var(--st-bg);
}
.st-exp-output-value {
  min-width: 0;
  flex: 1 1 auto;
  overflow-wrap: anywhere;
  color: var(--st-ink);
  font-size: 12px;
  line-height: 1.55;
  user-select: all;
}
.st-agg-url-origin {
  color: var(--st-ink-3);
}
.st-agg-url-prefix {
  color: var(--st-ink-2);
}
.st-agg-url-token {
  color: var(--st-brand-text);
  font-weight: 700;
}
.st-agg-url-query {
  color: var(--st-ink-2);
}
.st-exp-id-strip {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding-top: 9px;
  border-top: 1px dashed color-mix(in srgb, var(--st-brand-line) 70%, var(--st-line));
}
.st-exp-id-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
  flex: 1 1 auto;
}
.st-exp-quick {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 14px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-exp-import-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 36px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 550;
  text-decoration: none;
  white-space: nowrap;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-exp-import-btn:hover {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }
}
.st-exp-import-btn.is-disabled {
  cursor: not-allowed;
  opacity: 0.5;
}
.st-exp-quick.is-disabled {
  opacity: 0.85;
}
.st-exp-qr-box {
  display: flex;
  flex: none;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  padding: 8px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.st-exp-qr-box.is-placeholder {
  border-style: dashed;
}
.st-exp-qr-frame {
  padding: 5px;
  border-radius: 8px;
  background: #ffffff;
  box-shadow: 0 0 0 1px rgba(15, 23, 42, 0.08);
}
.st-exp-qr-svg {
  width: 104px;
  height: 104px;
  display: block;
}
.st-exp-qr-caption {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  max-width: 120px;
  line-height: 1.4;
  text-align: center;
}
.st-exp-qr-sub {
  display: none;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
}
.st-exp-qr-placeholder {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 104px;
  height: 104px;
  border-radius: 8px;
  background: var(--st-bg-soft);
}
.st-exp-token-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding: 9px 12px;
  border: 1px solid var(--st-line);
  border-left: 3px solid color-mix(in srgb, var(--st-violet) 65%, transparent);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 78%, var(--st-bg));
}
.st-exp-token-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
  flex: 1 1 auto;
}
.st-exp-token-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex: none;
  font-size: 11px;
  font-weight: 600;
  color: var(--st-ink-2);
}
.st-exp-token-value {
  display: inline-block;
  min-width: 0;
  max-width: 100%;
  padding: 2px 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
  color: var(--st-ink);
  word-break: break-all;
  user-select: all;
}
.st-exp-token-actions {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  flex: none;
}
.st-exp-token-actions :deep(.el-button + .el-button) {
  margin-left: 0;
}
@media (max-width: 639px) {
  .st-exp-token-bar,
  .st-exp-id-strip {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
  }
  .st-exp-token-meta,
  .st-exp-id-meta {
    flex: none;
    width: 100%;
  }
  .st-exp-token-actions {
    width: 100%;
    justify-content: flex-end;
  }
  .st-exp-token-actions :deep(.el-button) {
    min-height: 34px;
  }
  .st-exp-formats {
    grid-template-columns: minmax(0, 1fr);
  }
  .st-exp-output {
    padding: 11px 12px;
    gap: 9px;
  }
  .st-exp-output-row {
    flex-direction: column;
    align-items: stretch;
    padding: 9px 10px 9px 12px;
  }
  .st-exp-output-value {
    flex: none;
    width: 100%;
  }
  .st-exp-output-copy {
    width: 100%;
    min-height: 36px;
  }
  .st-exp-qr-box {
    flex-direction: row;
    align-items: center;
    justify-content: flex-start;
    gap: 12px;
    width: 100%;
    padding: 10px 12px;
  }
  .st-exp-qr-svg {
    width: 74px;
    height: 74px;
  }
  .st-exp-qr-placeholder {
    width: 84px;
    height: 84px;
    flex: none;
  }
  .st-exp-qr-caption {
    align-items: flex-start;
    max-width: none;
    text-align: left;
  }
  .st-exp-qr-sub {
    display: block;
  }
}
</style>
