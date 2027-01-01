<script setup lang="ts">
import { acceptLanguage, t } from "@shared/i18n";
import { ruleTargetLabel } from "../web/ruleCenterUi";
import { resolvePublicApiError } from "./errorMessages";
import { tagStyle } from "@shared/remoteConfig";
import type { RuleInspectTarget, RuleInspection } from "@shared/types";
import {
  CircleAlert,
  ClipboardCheck,
  FileText,
  RefreshCw,
  ScanSearch,
  Sparkles,
  Split,
  Upload,
} from "lucide-vue-next";
import { computed, nextTick, onMounted, ref } from "vue";
import { POPUP_OFFSET } from "../web/popupOffset";
import RuleInspectReportDialog from "../web/components/rule-inspect/RuleInspectReportDialog.vue";
import "../web/components/rule-inspect/rule-inspect.css";

interface InspectRequest {
  ruleId?: string;
  url?: string;
  content?: string;
  name?: string;
}

type PubSelectControl = {
  toggleMenu?: (event?: Event) => void;
  blur?: () => void;
};

const props = withDefaults(
  defineProps<{
    selectedKey?: string;
    lastReport?: RuleInspection | null;
  }>(),
  {
    selectedKey: "",
    lastReport: null,
  },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  "update:selectedKey": [value: string];
  "update:lastReport": [value: RuleInspection | null];
}>();

const targets = ref<RuleInspectTarget[]>([]);
const loadingTargets = ref(true);
const targetsLoaded = ref(false);
const targetsError = ref("");
const sourceQuery = ref("");
const inspecting = ref(false);
const fileError = ref("");
const externalFileName = ref("");
const reportOpen = ref(false);
const isDragOver = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);
const sourceSelectRef = ref<PubSelectControl | null>(null);
const sourceMenuOpen = ref(false);
let sourcePointerStartedOnClear = false;
let sourcePointerIsTouch = false;

const selectedTargetKey = computed({
  get: () => props.selectedKey,
  set: (value: string | undefined | null) => {
    emit("update:selectedKey", value ?? "");
  },
});

const report = computed<RuleInspection | null>({
  get: () => props.lastReport,
  set: (value) => emit("update:lastReport", value),
});

const selectedTarget = computed(
  () => targets.value.find((target) => target.key === selectedTargetKey.value) ?? null,
);

const customSource = computed(() => {
  const value = selectedTargetKey.value.trim();
  if (!value) return "";
  return targets.value.some((target) => target.key === value) ? "" : value;
});

const groupedTargets = computed(() => {
  const groups: Array<{ label: string; targets: RuleInspectTarget[] }> = [];
  for (const target of targets.value) {
    const label = target.group.trim() || t("common.other");
    let group = groups.find((item) => item.label === label);
    if (!group) {
      group = { label, targets: [] };
      groups.push(group);
    }
    group.targets.push(target);
  }
  return groups;
});

const matchedCapabilitiesCount = computed(() => {
  if (!report.value) return 0;
  return report.value.capabilities.filter((item) => item.count > 0).length;
});

function targetTagsForKey(key: string) {
  return targets.value.find((target) => target.key === key)?.tags ?? [];
}

function isClearIconClick(target: Element | null) {
  return Boolean(target?.closest(".el-select__clear"));
}

function clearTouchHoverState(host: EventTarget | null) {
  const root = host instanceof Element ? host.querySelector(".el-select") : null;
  root?.dispatchEvent(new MouseEvent("mouseleave"));
}

function sourceSelectAllowsInput(target: Element | null, isTouch: boolean) {
  const onInput = Boolean(target?.closest(".el-select__input"));
  return onInput && (!isTouch || sourceMenuOpen.value);
}

function handleSourceSelectPointerDown(event: PointerEvent) {
  const target = event.target as Element | null;
  sourcePointerIsTouch = event.pointerType === "touch";
  sourcePointerStartedOnClear = isClearIconClick(target);
  if (sourcePointerStartedOnClear) return;
  if (sourceSelectAllowsInput(target, sourcePointerIsTouch)) return;
  event.preventDefault();
}

function handleSourceSelectClick(event: MouseEvent) {
  const startedOnClear = sourcePointerStartedOnClear;
  const isTouch = sourcePointerIsTouch;
  sourcePointerStartedOnClear = false;
  if (startedOnClear) return;
  const target = event.target as Element | null;
  if (sourceSelectAllowsInput(target, isTouch)) return;
  event.preventDefault();
  event.stopPropagation();
  const wasOpen = sourceMenuOpen.value;
  sourceSelectRef.value?.toggleMenu?.(event);
  if (wasOpen) sourceSelectRef.value?.blur?.();
  if (isTouch) clearTouchHoverState(event.currentTarget);
}

function blurSourceSelect() {
  void nextTick(() => sourceSelectRef.value?.blur?.());
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const headers: Record<string, string> = {
    Accept: "application/json",
    "Accept-Language": acceptLanguage(),
  };
  if (init?.body != null) headers["Content-Type"] = "application/json";
  const res = await fetch(path, { ...init, headers: { ...headers, ...(init?.headers ?? {}) } });
  if (!res.ok) {
    let data: { code?: unknown; error?: unknown } | null = null;
    try {
      data = (await res.json()) as { code?: unknown; error?: unknown };
    } catch {
      // keep status fallback
    }
    throw new Error(resolvePublicApiError(data, res.status));
  }
  return (await res.json()) as T;
}

async function loadTargets() {
  loadingTargets.value = true;
  targetsError.value = "";
  try {
    const result = await request<{ targets?: RuleInspectTarget[] }>(
      "/api/public/rules/inspect/sources",
    );
    targets.value = Array.isArray(result.targets) ? result.targets : [];
    targetsLoaded.value = true;
    if (
      selectedTargetKey.value &&
      !isHttpRuleUrl(selectedTargetKey.value) &&
      !targets.value.some((target) => target.key === selectedTargetKey.value)
    ) {
      selectedTargetKey.value = "";
    }
  } catch (err) {
    targetsError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    loadingTargets.value = false;
  }
}

async function runInspection(payload: InspectRequest) {
  if (inspecting.value) return;
  inspecting.value = true;
  try {
    const data = await request<RuleInspection>("/api/public/rules/inspect", {
      method: "POST",
      body: JSON.stringify(payload),
    });
    report.value = data;
    reportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    emit("notify", t("common.ruleInspectionFailedError", { error: message }), "err");
  } finally {
    inspecting.value = false;
  }
}

function isHttpRuleUrl(value: string): boolean {
  try {
    const parsed = new URL(value);
    return ["http:", "https:"].includes(parsed.protocol) && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

function onSourceSelectInput(event: Event) {
  const target = event.target;
  if (target instanceof HTMLInputElement && target.classList.contains("el-select__input")) {
    sourceQuery.value = target.value;
  }
}

function onSourceChange() {
  sourceQuery.value = "";
  fileError.value = "";
  externalFileName.value = "";
  blurSourceSelect();
}

async function analyzeSource() {
  if (inspecting.value) return;
  const target = selectedTarget.value;
  if (target) {
    if (target.kind === "rule" && target.ruleId) {
      await runInspection({ ruleId: target.ruleId });
      return;
    }
    if (target.url) {
      await runInspection({ url: target.url, name: target.label || undefined });
    }
    return;
  }
  const raw = selectedTargetKey.value.trim() || sourceQuery.value.trim();
  if (!raw) {
    emit("notify", t("publicTools.chooseRuleConfigEnterRuleUrl"), "err");
    return;
  }
  if (!isHttpRuleUrl(raw)) {
    emit("notify", t("publicTools.enterValidHttpRuleUrl"), "err");
    return;
  }
  await runInspection({ url: raw });
}

function chooseExternalFile() {
  fileInput.value?.click();
}

async function processFile(file: File) {
  if (file.size > 1_048_576) {
    fileError.value = t("publicTools.externalRuleContentCannotExceed1");
    return;
  }
  try {
    const content = await file.text();
    externalFileName.value = file.name;
    fileError.value = "";
    selectedTargetKey.value = "";
    sourceQuery.value = "";
    await runInspection({ content, name: file.name });
  } catch (err) {
    fileError.value = t("publicTools.failedReadFileReason", {
      reason: err instanceof Error ? err.message : t("common.unknownError"),
    });
  }
}

async function onFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) return;
  await processFile(file);
}

function onDropzoneDragOver(event: DragEvent) {
  event.preventDefault();
  if (!inspecting.value) isDragOver.value = true;
}

function onDropzoneDragLeave() {
  isDragOver.value = false;
}

async function onDropzoneDrop(event: DragEvent) {
  event.preventDefault();
  isDragOver.value = false;
  if (inspecting.value) return;
  const file = event.dataTransfer?.files?.[0];
  if (!file) return;
  await processFile(file);
}

onMounted(async () => {
  await loadTargets();
});
</script>

<template>
  <div class="pub-inspect-view">
    <el-card shadow="never" class="pub-card pub-sheet">
      <header class="pub-sheet-head">
        <div class="pub-sheet-head__copy">
          <h1 class="pub-sheet-title">{{ t("publicTools.rulePolicyInspector") }}</h1>
          <p class="pub-sheet-desc">
            {{ t("publicTools.pickSiteRuleEnterExternalRule") }}
          </p>
        </div>
        <div v-if="report" class="pub-sheet-actions">
          <el-button
            native-type="button"
            class="pub-util-btn pub-util-btn--accent"
            :icon="ClipboardCheck"
            @click="reportOpen = true"
          >
            {{ t("publicTools.viewLastReport") }}
          </el-button>
        </div>
      </header>

      <div class="pub-sheet-body">
        <div class="pub-field">
          <div class="pub-label-row">
            <label class="pub-label" for="pub-ri-source-select" @click.prevent>{{ t("publicTools.ruleSource") }}</label>
            <span v-if="targetsLoaded && targets.length" class="pub-label-hint">
              {{ t("publicTools.countRulesAvailable", { count: targets.length }) }}
            </span>
          </div>

          <div class="pub-inspect-source-row">
            <div
              class="pub-select-host"
              @click.capture="handleSourceSelectClick"
              @pointerdown.capture="handleSourceSelectPointerDown"
            >
              <el-select
                id="pub-ri-source-select"
                ref="sourceSelectRef"
                v-model="selectedTargetKey"
                class="pub-select"
                :class="{ 'is-open': sourceMenuOpen }"
                fit-input-width
                filterable
                allow-create
                clearable
                :loading="loadingTargets && !targetsLoaded"
                :placeholder="t('publicTools.ruleUrlPlaceholder')"
                :aria-label="t('publicTools.ruleSource')"
                :no-data-text="t('publicTools.noRuleConfigsAvailable')"
                :no-match-text="t('common.noMatchingRuleConfigs')"
                :offset="POPUP_OFFSET"
                popper-class="pub-select-popper pub-select-popper--remote"
                @input="onSourceSelectInput"
                @visible-change="sourceMenuOpen = $event"
                @change="onSourceChange"
              >
                <template #label="{ label, value }">
                  <span class="pub-remote-selected">
                    <span class="pub-remote-selected__label">{{ label }}</span>
                    <span v-if="targetTagsForKey(String(value ?? '')).length" class="pub-remote-tags">
                      <span
                        v-for="(tag, tagIndex) in targetTagsForKey(String(value ?? ''))"
                        :key="`${tagIndex}-${tag.text}`"
                        class="pub-remote-tag"
                        :style="tagStyle(tag.color)"
                      >
                        {{ tag.text }}
                      </span>
                    </span>
                  </span>
                </template>
                <el-option
                  v-if="customSource"
                  :label="customSource"
                  :value="customSource"
                />
                <el-option-group
                  v-for="group in groupedTargets"
                  :key="group.label"
                  :label="group.label"
                >
                  <el-option
                    v-for="target in group.targets"
                    :key="target.key"
                    :label="target.label"
                    :value="target.key"
                  >
                    <span class="pub-remote-option">
                      <span class="pub-remote-option__label">{{ target.label }}</span>
                      <span v-if="target.tags?.length" class="pub-remote-tags">
                        <span
                          v-for="(tag, tagIndex) in target.tags"
                          :key="`${tagIndex}-${tag.text}`"
                          class="pub-remote-tag"
                          :style="tagStyle(tag.color)"
                        >
                          {{ tag.text }}
                        </span>
                      </span>
                    </span>
                  </el-option>
                </el-option-group>
              </el-select>
            </div>

            <el-button
              type="primary"
              native-type="button"
              class="pub-main-btn pub-main-btn--primary pub-inspect-start"
              :loading="inspecting"
              :icon="inspecting ? undefined : ScanSearch"
              :disabled="(!selectedTargetKey.trim() && !sourceQuery.trim()) || inspecting"
              @click="analyzeSource"
            >
              {{ inspecting ? t("publicTools.inspecting") : t("publicTools.startInspection") }}
            </el-button>
          </div>

          <p class="pub-field-desc">
            {{ t("publicTools.pickSiteRuleListEnterAny") }}
          </p>

          <div v-if="loadingTargets && !targetsLoaded" class="pub-inline-state" role="status">
            <RefreshCw class="pub-spin" aria-hidden="true" />
            <span>{{ t("publicTools.loadingRuleSources") }}</span>
          </div>
          <div v-else-if="targetsError" class="pub-inline-state pub-inline-state--error" role="alert">
            <CircleAlert aria-hidden="true" />
            <span>{{ t("publicTools.failedLoadRulesError", { error: targetsError }) }}</span>
            <button type="button" class="pub-inline-action" @click="loadTargets">
              {{ t("common.reload") }}
            </button>
          </div>
          <p v-else-if="targetsLoaded && !targets.length" class="pub-field-desc">
            {{ t("publicTools.noRuleConfigsAvailableEnterRule") }}
          </p>
        </div>

        <div class="pub-or-divider" aria-hidden="true">
          <span>{{ t("publicTools.uploadLocalFile") }}</span>
        </div>

        <div class="pub-field">
          <div
            class="pub-dropzone"
            :class="{ 'is-dragover': isDragOver, 'is-disabled': inspecting }"
            @dragover="onDropzoneDragOver"
            @dragleave="onDropzoneDragLeave"
            @drop="onDropzoneDrop"
          >
            <span class="pub-dropzone__icon" aria-hidden="true">
              <Upload />
            </span>
            <div class="pub-dropzone__copy">
              <strong class="pub-dropzone__title">
                {{ externalFileName ? t("publicTools.loadedFileName", { name: externalFileName }) : t("publicTools.dragRuleFileHereClickChoose") }}
              </strong>
              <p class="pub-dropzone__desc">
                {{ t("publicTools.supportsSubconverterAcl4ssrIniClashYaml") }}
              </p>
            </div>
            <el-button
              native-type="button"
              class="pub-dropzone__btn"
              :icon="Upload"
              :disabled="inspecting"
              @click="chooseExternalFile"
            >
              {{ t("publicTools.chooseFile") }}
            </el-button>
            <input
              ref="fileInput"
              type="file"
              accept=".ini,.conf,.yaml,.yml,.txt,.list"
              class="pub-sr-only"
              tabindex="-1"
              @change="onFileChange"
            />
          </div>

          <el-text v-if="fileError" type="danger" size="small" class="pub-error" role="alert">
            {{ fileError }}
          </el-text>
        </div>
      </div>

      <footer class="pub-inspect-foot">
        <div v-if="report" class="pub-inspect-recent">
          <div class="pub-inspect-recent__main">
            <div class="pub-inspect-recent__head">
              <span class="pub-result-state is-ready">
                <span class="pub-result-state__dot" aria-hidden="true" />
                {{ report.summary.format.toUpperCase() }}
              </span>
              <strong class="pub-inspect-recent__name">{{ report.name }}</strong>
            </div>
            <p class="pub-inspect-recent__meta">
              <span>{{ t("common.countRules", { count: report.summary.totalEntries }) }}</span>
              <span aria-hidden="true">·</span>
              <span>{{ t("inspection.countPolicyGroups", { count: report.summary.groupCount }) }}</span>
              <span aria-hidden="true">·</span>
              <span>{{ t("publicTools.matchedTotalCapabilitiesMatched", { matched: matchedCapabilitiesCount, total: report.capabilities.length }) }}</span>
              <template v-if="report.summary.finalTarget">
                <span aria-hidden="true">·</span>
                <span>{{ t("publicTools.finalTarget") }}<code :title="report.summary.finalTarget">{{ ruleTargetLabel(report.summary.finalTarget) }}</code></span>
              </template>
            </p>
          </div>
          <el-button
            type="primary"
            native-type="button"
            class="pub-main-btn pub-main-btn--primary pub-inspect-reopen"
            :icon="ClipboardCheck"
            @click="reportOpen = true"
          >
            {{ t("publicTools.viewFullReport") }}
          </el-button>
        </div>

        <ul v-else class="pub-inspect-pillars">
          <li>
            <span class="pub-inspect-pillar__icon" aria-hidden="true">
              <Sparkles />
            </span>
            <div class="pub-inspect-pillar__copy">
              <strong>{{ t("inspection.featureProfile") }}</strong>
              <p>{{ t("publicTools.detectsAiStreamingAdBlockingCoverage") }}</p>
            </div>
          </li>
          <li>
            <span class="pub-inspect-pillar__icon" aria-hidden="true">
              <Split />
            </span>
            <div class="pub-inspect-pillar__copy">
              <strong>{{ t("inspection.routingStrategyAnalysis") }}</strong>
              <p>{{ t("publicTools.inspectionHint") }}</p>
            </div>
          </li>
          <li>
            <span class="pub-inspect-pillar__icon" aria-hidden="true">
              <FileText />
            </span>
            <div class="pub-inspect-pillar__copy">
              <strong>{{ t("publicTools.ruleDetailsStructure") }}</strong>
              <p>{{ t("publicTools.filterBrowseFullEntriesTypeTarget") }}</p>
            </div>
          </li>
        </ul>
      </footer>
    </el-card>

    <RuleInspectReportDialog
      v-model:open="reportOpen"
      :report="report"
      variant="public"
    />
  </div>
</template>
