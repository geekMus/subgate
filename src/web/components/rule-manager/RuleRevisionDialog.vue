<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  DynamicRule,
  RuleDetail,
  RuleRevisionDetail,
  RuleRevisionMeta,
} from "@shared/types";
import {
  FileDiff,
  History,
  RefreshCw,
  RotateCcw,
} from "lucide-vue-next";
import { computed, reactive, ref, watch } from "vue";
import { api } from "../../api";
import { formatBytes, formatFullTime, formatTime } from "../../format";
import { ruleStatusLabel } from "../../ruleCenterUi";
import CodeViewer, { type CodeViewerLine } from "../ui/CodeViewer.vue";
import ConfirmDialog from "../ui/ConfirmDialog.vue";
import EmptyState from "../ui/EmptyState.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiHelpTip from "../ui/UiHelpTip.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    ruleId: string;
    ruleName?: string;
    currentRule: DynamicRule;
    canRestore?: boolean;
  }>(),
  { ruleName: "", canRestore: false },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  restored: [detail: RuleDetail];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

interface DiffLine {
  kind: "same" | "add" | "remove";
  text: string;
  oldNum: number | null;
  newNum: number | null;
}

interface DiffDisplayRow {
  type: "line" | "ellipsis";
  key: string;
  line?: DiffLine;
  hiddenCount?: number;
}

const listLoading = ref(false);
const listError = ref("");
const items = ref<RuleRevisionMeta[]>([]);

const selectedId = ref<number | null>(null);
const detailLoading = ref(false);
const detailError = ref("");
const detailCache = reactive<Record<number, RuleRevisionDetail>>({});
const changesOnly = ref(true);

const confirmTarget = ref<RuleRevisionMeta | null>(null);
const restoring = ref(false);

let listRequestSeq = 0;
let detailRequestSeq = 0;

const selectedMeta = computed(
  () => items.value.find((item) => item.id === selectedId.value) ?? null,
);

const selectedDetail = computed<RuleRevisionDetail | null>(() =>
  selectedId.value !== null ? (detailCache[selectedId.value] ?? null) : null,
);

const dialogDescription = computed(() =>
  props.ruleName
    ? t("ruleHistory.snapshotHistoryName", { name: props.ruleName })
    : t("ruleHistory.ruleSnapshotHistory"),
);

function sourceLabel(source: string): string {
  if (source === "publish") return t("ruleHistory.prePublish");
  if (source === "restore") return t("ruleHistory.preRestore");
  return source || t("common.unknown");
}

function cachedStatus(id: number): string | null {
  return detailCache[id]?.snapshot.status ?? null;
}

function comparableRuleJson(rule: DynamicRule): string {
  const normalized = {
    name: rule.name,
    description: rule.description,
    status: rule.status,
    source: rule.source,
    spec: rule.spec,
    profile: rule.profile,
  };
  return JSON.stringify(normalized, null, 2);
}

/**
 * Simple LCS line diff (zero external dependencies).
 * Trims common prefix/suffix first to keep DP compact, and falls back gracefully
 * if the changed middle hunk is unusually large.
 */
function computeLineDiff(oldLines: string[], newLines: string[]): DiffLine[] {
  let prefix = 0;
  const minLen = Math.min(oldLines.length, newLines.length);
  while (prefix < minLen && oldLines[prefix] === newLines[prefix]) {
    prefix++;
  }

  let suffix = 0;
  while (
    suffix < minLen - prefix &&
    oldLines[oldLines.length - 1 - suffix] === newLines[newLines.length - 1 - suffix]
  ) {
    suffix++;
  }

  const out: DiffLine[] = [];
  for (let i = 0; i < prefix; i++) {
    out.push({ kind: "same", text: oldLines[i] ?? "", oldNum: i + 1, newNum: i + 1 });
  }

  const midOld = oldLines.slice(prefix, oldLines.length - suffix);
  const midNew = newLines.slice(prefix, newLines.length - suffix);
  const m = midOld.length;
  const n = midNew.length;

  if (m === 0 && n === 0) {
    // identical
  } else if (m === 0) {
    for (let j = 0; j < n; j++) {
      out.push({ kind: "add", text: midNew[j] ?? "", oldNum: null, newNum: prefix + j + 1 });
    }
  } else if (n === 0) {
    for (let i = 0; i < m; i++) {
      out.push({ kind: "remove", text: midOld[i] ?? "", oldNum: prefix + i + 1, newNum: null });
    }
  } else if (m * n > 2_000_000) {
    for (let i = 0; i < m; i++) {
      out.push({ kind: "remove", text: midOld[i] ?? "", oldNum: prefix + i + 1, newNum: null });
    }
    for (let j = 0; j < n; j++) {
      out.push({ kind: "add", text: midNew[j] ?? "", oldNum: null, newNum: prefix + j + 1 });
    }
  } else {
    const cols = n + 1;
    const dp = new Int32Array((m + 1) * cols);
    for (let i = m - 1; i >= 0; i--) {
      const rowOffset = i * cols;
      const nextRowOffset = (i + 1) * cols;
      for (let j = n - 1; j >= 0; j--) {
        if (midOld[i] === midNew[j]) {
          dp[rowOffset + j] = (dp[nextRowOffset + j + 1] ?? 0) + 1;
        } else {
          const down = dp[nextRowOffset + j] ?? 0;
          const right = dp[rowOffset + j + 1] ?? 0;
          dp[rowOffset + j] = down >= right ? down : right;
        }
      }
    }

    let i = 0;
    let j = 0;
    while (i < m && j < n) {
      if (midOld[i] === midNew[j]) {
        out.push({
          kind: "same",
          text: midOld[i] ?? "",
          oldNum: prefix + i + 1,
          newNum: prefix + j + 1,
        });
        i++;
        j++;
      } else if ((dp[(i + 1) * cols + j] ?? 0) >= (dp[i * cols + j + 1] ?? 0)) {
        out.push({ kind: "remove", text: midOld[i] ?? "", oldNum: prefix + i + 1, newNum: null });
        i++;
      } else {
        out.push({ kind: "add", text: midNew[j] ?? "", oldNum: null, newNum: prefix + j + 1 });
        j++;
      }
    }
    while (i < m) {
      out.push({ kind: "remove", text: midOld[i] ?? "", oldNum: prefix + i + 1, newNum: null });
      i++;
    }
    while (j < n) {
      out.push({ kind: "add", text: midNew[j] ?? "", oldNum: null, newNum: prefix + j + 1 });
      j++;
    }
  }

  for (let k = 0; k < suffix; k++) {
    const oldIdx = oldLines.length - suffix + k;
    const newIdx = newLines.length - suffix + k;
    out.push({
      kind: "same",
      text: oldLines[oldIdx] ?? "",
      oldNum: oldIdx + 1,
      newNum: newIdx + 1,
    });
  }

  return out;
}

const diffLines = computed<DiffLine[]>(() => {
  const detail = selectedDetail.value;
  if (!detail) return [];
  const currentLines = comparableRuleJson(props.currentRule).split("\n");
  const snapshotLines = comparableRuleJson(detail.snapshot).split("\n");
  return computeLineDiff(currentLines, snapshotLines);
});

const diffStats = computed(() => {
  let added = 0;
  let removed = 0;
  for (const line of diffLines.value) {
    if (line.kind === "add") added++;
    else if (line.kind === "remove") removed++;
  }
  return { added, removed };
});

const displayRows = computed<DiffDisplayRow[]>(() => {
  const lines = diffLines.value;
  if (!lines.length) return [];
  if (!changesOnly.value) {
    return lines.map((line, index) => ({ type: "line", key: `l-${index}`, line }));
  }

  const context = 3;
  const visible = new Array<boolean>(lines.length).fill(false);
  for (let i = 0; i < lines.length; i++) {
    if (lines[i]?.kind !== "same") {
      const start = Math.max(0, i - context);
      const end = Math.min(lines.length - 1, i + context);
      for (let k = start; k <= end; k++) visible[k] = true;
    }
  }

  const rows: DiffDisplayRow[] = [];
  let hiddenRun = 0;
  for (let i = 0; i < lines.length; i++) {
    if (visible[i]) {
      if (hiddenRun > 0) {
        rows.push({ type: "ellipsis", key: `e-${i}`, hiddenCount: hiddenRun });
        hiddenRun = 0;
      }
      rows.push({ type: "line", key: `l-${i}`, line: lines[i] });
    } else {
      hiddenRun++;
    }
  }
  if (hiddenRun > 0 && rows.length > 0) {
    rows.push({ type: "ellipsis", key: `e-end`, hiddenCount: hiddenRun });
  }
  return rows;
});

const selectedSnapshotJson = computed(() =>
  selectedDetail.value ? comparableRuleJson(selectedDetail.value.snapshot) : "",
);

const diffViewerLines = computed<CodeViewerLine[]>(() =>
  displayRows.value.map((row) => {
    if (row.type === "ellipsis") {
      return {
        kind: "ellipsis",
        text: t("ruleHistory.countUnchangedLinesCollapsed", { count: row.hiddenCount ?? 0 }),
      };
    }
    const line = row.line!;
    return {
      kind: line.kind === "add" ? "add" : line.kind === "remove" ? "del" : "normal",
      oldNum: line.oldNum,
      newNum: line.newNum,
      text: line.text,
    };
  }),
);

function clearCache() {
  for (const key of Object.keys(detailCache)) {
    delete detailCache[Number(key)];
  }
}

async function loadRevisions() {
  if (!props.ruleId) return;
  const seq = ++listRequestSeq;
  listLoading.value = true;
  listError.value = "";
  try {
    const res = await api.ruleRevisions(props.ruleId, 20);
    if (seq !== listRequestSeq) return;
    items.value = res.items ?? [];
    if (items.value.length === 0) {
      selectedId.value = null;
      detailError.value = "";
      return;
    }
    const stillExists =
      selectedId.value !== null && items.value.some((item) => item.id === selectedId.value);
    const nextId = stillExists ? selectedId.value! : items.value[0]!.id;
    void selectRevision(nextId);
  } catch (err) {
    if (seq !== listRequestSeq) return;
    listError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (seq === listRequestSeq) listLoading.value = false;
  }
}

async function selectRevision(revId: number) {
  selectedId.value = revId;
  detailError.value = "";
  if (detailCache[revId]) {
    detailLoading.value = false;
    return;
  }
  if (!props.ruleId) return;
  const seq = ++detailRequestSeq;
  detailLoading.value = true;
  try {
    const detail = await api.ruleRevision(props.ruleId, revId);
    if (seq !== detailRequestSeq) return;
    detailCache[revId] = detail;
  } catch (err) {
    if (seq !== detailRequestSeq) return;
    detailError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (seq === detailRequestSeq) detailLoading.value = false;
  }
}

function requestRestore(item: RuleRevisionMeta) {
  if (!props.canRestore || restoring.value) return;
  confirmTarget.value = item;
}

async function confirmRestore() {
  const target = confirmTarget.value;
  if (!target || !props.ruleId || restoring.value) return;
  restoring.value = true;
  try {
    const detail = await api.restoreRuleRevision(props.ruleId, target.id);
    confirmTarget.value = null;
    emit("restored", detail);
    emit("update:open", false);
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
  } finally {
    restoring.value = false;
  }
}

watch(
  () => [props.open, props.ruleId] as const,
  ([open, ruleId], prev) => {
    if (!open) {
      confirmTarget.value = null;
      return;
    }
    if (!prev || prev[1] !== ruleId) {
      clearCache();
      selectedId.value = null;
      items.value = [];
    }
    void loadRevisions();
  },
);
</script>

<template>
  <UiDialog
    :open="open"
    size="xl"
    fill-height
    :title="t('admin.revisionHistory')"
    :description="dialogDescription"
    @update:open="(val) => emit('update:open', val)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--violet" aria-hidden="true">
        <History class="h-4 w-4" />
      </span>
    </template>

    <template #header-actions>
      <UiHelpTip
        :title="t('ruleHistory.revisionRetention')"
        :text="t('ruleHistory.snapshotRetention')"
        :label="t('ruleHistory.viewRevisionRetentionInfo')"
        placement="bottom"
      />
      <UiButton
        type="button"
        variant="quiet"
        size="sm"
        :loading="listLoading"
        :title="t('admin.refresh')"
        :aria-label="t('admin.refresh')"
        @click="loadRevisions"
      >
        <RefreshCw class="h-3.5 w-3.5" />
        <span class="hidden sm:inline">{{ t("admin.refresh") }}</span>
      </UiButton>
    </template>

    <div class="sg-rev-root">
      <div v-if="listLoading && !items.length" class="sg-rev-state">
        <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
        <span>{{ t("ruleHistory.loadingRevisionHistory") }}</span>
      </div>

      <div v-else-if="listError && !items.length" class="sg-rev-state sg-rev-state--col">
        <p class="text-sm text-danger m-0">{{ t("ruleHistory.failedLoadRevisionHistoryError", { error: listError }) }}</p>
        <UiButton type="button" variant="quiet" size="sm" @click="loadRevisions">
          {{ t("common.reload") }}
        </UiButton>
      </div>

      <EmptyState
        v-else-if="!items.length"
        :icon="History"
        :title="t('ruleHistory.noRevisionHistoryYet')"
        :description="t('ruleHistory.snapshotHint')"
      />

      <div v-else class="sg-rev-grid">
        <!-- Left column: revision list -->
        <section class="sg-rev-list-pane" :aria-label="t('ruleHistory.revisionHistoryList')">
          <div class="sg-rev-pane-head">
            <span class="sg-rev-pane-title">{{ t("ruleHistory.snapshotsCount", { count: items.length }) }}</span>
            <span v-if="!canRestore" class="sg-rev-readonly-hint">
              {{ t("ruleHistory.readOnlyView") }}
            </span>
          </div>

          <div class="sg-rev-list" role="listbox" :aria-label="t('ruleHistory.revisionHistoryList')">
            <div
              v-for="item in items"
              :key="item.id"
              role="option"
              :aria-selected="selectedId === item.id"
              class="sg-rev-item"
              :class="{ 'is-selected': selectedId === item.id }"
              @click="selectRevision(item.id)"
            >
              <div class="sg-rev-item-top">
                <span class="sg-rev-time mono" :title="formatFullTime(item.createdAt)">
                  {{ formatTime(item.createdAt) }}
                </span>
                <span
                  class="sg-rev-badge"
                  :class="item.source === 'restore' ? 'sg-rev-badge--restore' : 'sg-rev-badge--publish'"
                >
                  {{ sourceLabel(item.source) }}
                </span>
                <span
                  v-if="cachedStatus(item.id)"
                  class="sg-rev-badge sg-rev-badge--status"
                >
                  {{ ruleStatusLabel(cachedStatus(item.id)!) }}
                </span>
              </div>

              <div class="sg-rev-item-meta">
                <span class="mono">#{{ item.id }}</span>
                <span class="sg-rev-dot" aria-hidden="true">·</span>
                <span class="mono">{{ formatBytes(item.size) }}</span>
              </div>

              <div class="sg-rev-item-actions" @click.stop>
                <button
                  type="button"
                  class="sg-rev-action-btn"
                  :class="{ 'is-active': selectedId === item.id }"
                  @click="selectRevision(item.id)"
                >
                  <FileDiff class="h-3.5 w-3.5" />
                  <span>{{ t("ruleHistory.viewDiff") }}</span>
                </button>
                <button
                  type="button"
                  class="sg-rev-action-btn sg-rev-action-btn--restore"
                  :disabled="!canRestore || restoring"
                  :title="canRestore ? t('ruleHistory.restoreRevisionDraft') : t('ruleHistory.switchEditModeRestoreRevision')"
                  @click="requestRestore(item)"
                >
                  <RotateCcw class="h-3.5 w-3.5" />
                  <span>{{ t("admin.restore") }}</span>
                </button>
              </div>
            </div>
          </div>
        </section>

        <!-- Right column: diff viewer -->
        <section class="sg-rev-diff-pane" :aria-label="t('ruleHistory.revisionDiff')">
          <div class="sg-rev-pane-head sg-rev-pane-head--wrap">
            <div class="sg-rev-diff-title-row">
              <span class="sg-rev-pane-title">
                {{
                  selectedMeta
                    ? t("ruleHistory.diffSnapshotId", { id: selectedMeta.id })
                    : t("ruleHistory.revisionDiff")
                }}
              </span>
              <span
                v-if="selectedDetail"
                class="sg-rev-badge sg-rev-badge--status"
              >
                {{ ruleStatusLabel(selectedDetail.snapshot.status) }}
              </span>
              <span v-if="selectedDetail" class="sg-rev-stat-add mono">
                +{{ diffStats.added }}
              </span>
              <span v-if="selectedDetail" class="sg-rev-stat-del mono">
                -{{ diffStats.removed }}
              </span>
            </div>

            <div class="sg-rev-diff-controls">
              <button
                v-if="selectedDetail && (diffStats.added > 0 || diffStats.removed > 0)"
                type="button"
                class="sg-rev-toggle-btn"
                @click="changesOnly = !changesOnly"
              >
                {{ changesOnly ? t("ruleHistory.showAll") : t("ruleHistory.changesOnly") }}
              </button>
              <UiButton
                v-if="selectedMeta"
                type="button"
                variant="primary"
                size="sm"
                :disabled="!canRestore || restoring"
                :title="canRestore ? t('ruleHistory.restoreRevisionDraft') : t('ruleHistory.switchEditModeRestoreRevision')"
                @click="requestRestore(selectedMeta)"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                <span>{{ t("ruleHistory.restoreRevision") }}</span>
              </UiButton>
            </div>
          </div>

          <div v-if="selectedDetail" class="sg-rev-diff-legend">
            <span>{{ t("ruleHistory.diffDirectionCurrentRuleSelectedSnapshot") }}</span>
            <span class="mono">{{ formatFullTime(selectedDetail.createdAt) }}</span>
          </div>

          <div v-if="detailLoading" class="sg-rev-state">
            <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
            <span>{{ t("ruleHistory.loadingSnapshotDetails") }}</span>
          </div>

          <div v-else-if="detailError" class="sg-rev-state sg-rev-state--col">
            <p class="text-sm text-danger m-0">{{ t("ruleHistory.failedLoadSnapshotDetailsError", { error: detailError }) }}</p>
            <UiButton
              v-if="selectedId !== null"
              type="button"
              variant="quiet"
              size="sm"
              @click="selectRevision(selectedId)"
            >
              {{ t("admin.retry") }}
            </UiButton>
          </div>

          <div v-else-if="!selectedDetail" class="sg-rev-state">
            <span>{{ t("ruleHistory.selectSnapshotLeftViewDiff") }}</span>
          </div>

          <div
            v-else-if="diffStats.added === 0 && diffStats.removed === 0"
            class="sg-rev-state"
          >
            <span>{{ t("ruleHistory.noChanges") }}</span>
          </div>

          <CodeViewer
            v-else
            class="sg-rev-cv"
            :lines="diffViewerLines"
            language="json"
            diff-mode
            height-mode="fill"
            :show-header="true"
            :title="t('ruleHistory.jsonDiff')"
            lang-badge="diff"
            :copy-text="selectedSnapshotJson"
            :copy-label="t('ruleHistory.copySnapshot')"
            hide-count
            @copied="emit('notify', t('admin.copiedClipboard'), 'ok')"
            @copy-error="emit('notify', t('common.copyFailed'), 'err')"
          />
        </section>
      </div>
    </div>

    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" @click="emit('update:open', false)">
        {{ t("common.close") }}
      </UiButton>
    </template>
  </UiDialog>

  <ConfirmDialog
    :open="Boolean(confirmTarget)"
    :title="t('ruleHistory.confirmRestoreRevision')"
    :message="
      confirmTarget
        ? t('ruleHistory.confirmRestoreSnapshot', {
            id: confirmTarget.id,
            time: formatFullTime(confirmTarget.createdAt),
          })
        : ''
    "
    :confirm-label="t('ruleHistory.confirmRestore')"
    tone="primary"
    :loading="restoring"
    @update:open="(val) => { if (!val && !restoring) confirmTarget = null; }"
    @confirm="confirmRestore"
  />
</template>

<style scoped>
.sg-rev-root {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-height: 0;
  height: clamp(380px, calc(min(94dvh, 860px) - 188px), 700px);
}

.sg-rev-state {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 220px;
  padding: 24px 16px;
  color: var(--st-ink-3);
  font-size: 13px;
  text-align: center;
}

.sg-rev-state--col {
  flex-direction: column;
  gap: 12px;
}

.sg-rev-grid {
  display: grid;
  flex: 1 1 0;
  min-height: 0;
  grid-template-columns: minmax(270px, 330px) minmax(0, 1fr);
  gap: 14px;
  align-items: stretch;
}

.sg-rev-list-pane,
.sg-rev-diff-pane {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg-soft);
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.sg-rev-pane-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 10px 12px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-rev-pane-head--wrap {
  flex-wrap: wrap;
}

.sg-rev-pane-title {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-rev-readonly-hint {
  font-size: 11px;
  color: var(--st-ink-3);
}

.sg-rev-list {
  display: flex;
  flex: 1 1 0;
  min-height: 0;
  flex-direction: column;
  overflow-y: auto;
}

.sg-rev-item {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border-bottom: 1px solid var(--st-line);
  background: transparent;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), border-color var(--st-t-fast) var(--st-ease);
}

.sg-rev-item:last-child {
  border-bottom: none;
}

.sg-rev-item:hover {
  background: var(--st-bg);
}

.sg-rev-item.is-selected {
  background: color-mix(in srgb, var(--st-brand) 9%, var(--st-bg));
  box-shadow: inset 3px 0 0 var(--st-brand);
}

.sg-rev-item-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-rev-time {
  font-size: 12px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-rev-badge {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
  line-height: 1;
}

.sg-rev-badge--publish {
  background: color-mix(in srgb, var(--st-brand) 14%, transparent);
  color: var(--st-brand);
}

.sg-rev-badge--restore {
  background: color-mix(in srgb, var(--st-warn, #d97706) 15%, transparent);
  color: var(--st-warn, #d97706);
}

.sg-rev-badge--status {
  background: var(--st-bg);
  border: 1px solid var(--st-line);
  color: var(--st-ink-2);
}

.sg-rev-item-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.sg-rev-dot {
  opacity: 0.6;
}

.sg-rev-item-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 2px;
}

.sg-rev-action-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 28px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  transition: all var(--st-t-fast) var(--st-ease);
}

.sg-rev-action-btn:hover:not(:disabled) {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.sg-rev-action-btn.is-active {
  border-color: color-mix(in srgb, var(--st-brand) 55%, var(--st-line));
  color: var(--st-brand);
}

.sg-rev-action-btn--restore:hover:not(:disabled) {
  border-color: var(--st-brand);
  color: var(--st-brand);
}

.sg-rev-action-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.sg-rev-diff-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-rev-diff-controls {
  display: flex;
  align-items: center;
  gap: 8px;
}

.sg-rev-toggle-btn {
  display: inline-flex;
  align-items: center;
  min-height: 28px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
}

.sg-rev-toggle-btn:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.sg-rev-stat-add {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--st-ok-soft);
  font-size: 11px;
  font-weight: 600;
  color: var(--st-ok);
}

.sg-rev-stat-del {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--st-danger-soft);
  font-size: 11px;
  font-weight: 600;
  color: var(--st-danger);
}

.sg-rev-diff-legend {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 6px 12px;
  border-bottom: 1px solid var(--st-line);
  font-size: 11px;
  color: var(--st-ink-3);
}

.sg-rev-cv {
  border: 0;
  border-radius: 0;
}

@media (max-width: 899px) {
  .sg-rev-root {
    height: auto;
    min-height: 320px;
  }

  .sg-rev-grid {
    grid-template-columns: minmax(0, 1fr);
    gap: 12px;
  }

  .sg-rev-list {
    flex: none;
    max-height: 240px;
  }

  .sg-rev-cv :deep(.st-cv-body) {
    max-height: 360px;
  }

  .sg-rev-action-btn,
  .sg-rev-toggle-btn {
    min-height: 34px;
    padding: 0 11px;
    font-size: 12px;
  }
}
</style>
