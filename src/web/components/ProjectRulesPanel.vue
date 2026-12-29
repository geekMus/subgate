<script setup lang="ts">
// 项目规则面板：默认仅展示规则名称、简介、状态与核心操作，技术细节（分支/时间/哈希/路径）折叠在「详情」内。
import { computed, onMounted, reactive, ref } from "vue";
import { ChevronDown, Copy, RefreshCw } from "lucide-vue-next";
import { t } from "@shared/i18n";
import type { ProjectRuleChannel, ProjectRulesReport } from "@shared/types";
import { api, ApiError } from "../api";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{ notify: [message: string, kind?: "ok" | "err"] }>();

const report = ref<ProjectRulesReport | null>(null);
const loading = ref(false);
const refreshing = ref(false);
const busyKey = ref<string | null>(null);
const error = ref("");
const expandedDetails = reactive<Record<string, boolean>>({});

const appliedSet = computed(() => {
  const set = new Set<string>();
  for (const [id, channel] of report.value?.applied ?? []) set.add(`${id}:${channel}`);
  return set;
});

const channels = computed<ProjectRuleChannel[]>(() => {
  const list = report.value?.channels ?? [];
  return list.filter((item) => item.items.length > 0 || item.error);
});

function channelLabel(channel: string): string {
  return channel === "test" ? t("测试版") : t("正式版");
}

function formatTime(ts: number): string {
  if (!ts) return t("尚未同步");
  try {
    return new Date(ts).toLocaleString();
  } catch {
    return "—";
  }
}

function shortSha(sha: string): string {
  return sha ? sha.slice(0, 8) : "—";
}

function detailKey(id: string, channel: string): string {
  return `${channel}:${id}`;
}

function isDetailOpen(id: string, channel: string): boolean {
  return Boolean(expandedDetails[detailKey(id, channel)]);
}

function toggleDetail(id: string, channel: string): void {
  const key = detailKey(id, channel);
  expandedDetails[key] = !expandedDetails[key];
}

function isApplied(id: string, channel: string): boolean {
  return appliedSet.value.has(`${id}:${channel}`);
}

function routePath(id: string, channel: string): string {
  const suffix = channel === "test" ? "--dev" : "";
  return `/__sg/rules/${id}${suffix}.ini`;
}

async function load(): Promise<void> {
  loading.value = true;
  error.value = "";
  try {
    report.value = await api.projectRules();
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    loading.value = false;
  }
}

async function refresh(): Promise<void> {
  refreshing.value = true;
  error.value = "";
  try {
    const next = await api.refreshProjectRules();
    // 首次失败时 report 可能为 null，直接展开会丢 enabled/source 等元字段
    report.value = report.value ? { ...report.value, ...next } : next;
    emit("notify", t("项目规则已刷新"), "ok");
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : String(err);
    emit("notify", error.value, "err");
  } finally {
    refreshing.value = false;
  }
}

async function toggleApply(id: string, channel: string): Promise<void> {
  const key = `${id}:${channel}`;
  busyKey.value = key;
  try {
    if (isApplied(id, channel)) {
      await api.removeProjectRule(id, channel);
      emit("notify", t("已从规则配置移除"), "ok");
    } else {
      const res = await api.applyProjectRule(id, channel);
      emit("notify", res.added === false ? t("该规则已在规则配置中") : t("已加入规则配置"), "ok");
    }
    await load();
  } catch (err) {
    emit("notify", err instanceof ApiError ? err.message : String(err), "err");
  } finally {
    busyKey.value = null;
  }
}

async function copyLink(id: string, channel: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(routePath(id, channel));
    emit("notify", t("规则链接已复制"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

onMounted(load);
</script>

<template>
  <section class="st-card sg-pr" :aria-label="t('项目规则')">
    <div class="sg-pr-head">
      <div class="sg-pr-head-copy">
        <h2 class="st-card-title">{{ t("项目规则") }}</h2>
        <p class="st-card-meta">
          {{ t("正式版跟随 main，测试版跟随 dev；改规则不需要发版，测试版只在显式加入后生效。") }}
        </p>
      </div>
      <UiButton
        type="button"
        variant="quiet"
        size="sm"
        class="sg-pr-refresh-btn"
        :loading="refreshing"
        :title="t('立即刷新')"
        :aria-label="t('立即刷新')"
        @click="refresh"
      >
        <RefreshCw v-if="!refreshing" class="h-3.5 w-3.5" aria-hidden="true" />
        <span class="sg-pr-refresh-text">{{ refreshing ? t("刷新中") : t("立即刷新") }}</span>
      </UiButton>
    </div>

    <p v-if="error" class="sg-pr-alert" role="alert">{{ error }}</p>

    <p v-if="report && report.enabled === false" class="sg-pr-hint">
      {{ t("项目规则目录未启用，请在设置中开启后再试。") }}
    </p>

    <p v-else-if="loading && !report" class="sg-pr-hint">{{ t("正在读取项目规则…") }}</p>

    <div v-for="item in channels" :key="item.channel" class="sg-pr-channel">
      <div class="sg-pr-channel-head">
        <span class="sg-pr-badge" :class="item.channel === 'test' ? 'is-test' : 'is-stable'">
          {{ channelLabel(item.channel) }}
        </span>
        <span v-if="item.stale" class="sg-pr-meta is-warn">{{ t("使用缓存") }}</span>
        <span
          v-if="item.channel === 'test' && report?.testMatchesStable"
          class="sg-pr-meta is-warn"
        >
          {{ t("与正式版内容一致，可移除测试版") }}
        </span>
      </div>

      <p v-if="item.error" class="sg-pr-alert" role="alert">{{ item.error }}</p>

      <ul class="sg-pr-list">
        <li v-for="rule in item.items" :key="rule.id" class="sg-pr-item">
          <div class="sg-pr-item-row">
            <div class="sg-pr-item-main">
              <div class="sg-pr-item-title">
                <span class="sg-pr-item-label">{{ rule.label }}</span>
                <span v-if="isApplied(rule.id, item.channel)" class="sg-pr-badge is-used">
                  {{ t("已使用") }}
                </span>
              </div>
              <p v-if="rule.description" class="sg-pr-item-desc">{{ rule.description }}</p>
            </div>
            <div class="sg-pr-item-actions">
              <UiButton
                v-if="isApplied(rule.id, item.channel)"
                type="button"
                variant="danger-quiet"
                size="sm"
                class="sg-pr-act-btn"
                :loading="busyKey === `${rule.id}:${item.channel}`"
                @click="toggleApply(rule.id, item.channel)"
              >
                {{ t("移除") }}
              </UiButton>
              <UiButton
                v-else
                type="button"
                variant="primary"
                size="sm"
                class="sg-pr-act-btn"
                :loading="busyKey === `${rule.id}:${item.channel}`"
                @click="toggleApply(rule.id, item.channel)"
              >
                {{ t("加入规则配置") }}
              </UiButton>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="sg-pr-act-btn sg-pr-copy-btn"
                :title="t('复制链接')"
                @click="copyLink(rule.id, item.channel)"
              >
                <Copy class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ t("复制链接") }}</span>
              </UiButton>
              <button
                type="button"
                class="sg-pr-detail-btn"
                :aria-expanded="isDetailOpen(rule.id, item.channel)"
                @click="toggleDetail(rule.id, item.channel)"
              >
                <span>{{ t("详情") }}</span>
                <ChevronDown
                  class="sg-pr-detail-chevron h-3.5 w-3.5"
                  :class="{ 'is-open': isDetailOpen(rule.id, item.channel) }"
                  aria-hidden="true"
                />
              </button>
            </div>
          </div>

          <dl v-if="isDetailOpen(rule.id, item.channel)" class="sg-pr-detail">
            <div class="sg-pr-detail-pair">
              <dt>{{ t("分支") }}</dt>
              <dd class="mono">{{ item.branch }}</dd>
            </div>
            <div class="sg-pr-detail-pair">
              <dt>{{ t("同步时间") }}</dt>
              <dd>{{ formatTime(item.fetchedAt) }}</dd>
            </div>
            <div class="sg-pr-detail-pair">
              <dt>{{ t("校验哈希") }}</dt>
              <dd class="mono">{{ shortSha(rule.sha256) }}</dd>
            </div>
            <div class="sg-pr-detail-pair sg-pr-detail-pair--wide">
              <dt>{{ t("规则路径") }}</dt>
              <dd class="mono sg-pr-detail-path">{{ routePath(rule.id, item.channel) }}</dd>
            </div>
          </dl>
        </li>
      </ul>
    </div>

    <p v-if="report && report.enabled !== false && !channels.length" class="sg-pr-hint">
      {{ t("尚未拉取到项目规则，点击「立即刷新」重试。") }}
    </p>
  </section>
</template>

<style scoped>
.sg-pr {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.sg-pr-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}
.sg-pr-head-copy {
  flex: 1 1 auto;
  min-width: 0;
}
.sg-pr-refresh-btn {
  flex-shrink: 0;
  width: auto;
}
.sg-pr-channel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 12px;
  border-top: 1px solid var(--st-line);
}
.sg-pr-channel-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.sg-pr-badge {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.4;
  padding: 2px 8px;
  border-radius: 999px;
}
.sg-pr-badge.is-stable {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.sg-pr-badge.is-test {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.sg-pr-badge.is-used {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.sg-pr-meta {
  font-size: 12px;
  color: var(--st-ink-3);
}
.sg-pr-meta.is-warn {
  color: var(--st-warn);
}
.sg-pr-alert {
  font-size: 12px;
  color: var(--st-danger);
  background: var(--st-danger-soft);
  border: 1px solid color-mix(in srgb, var(--st-danger) 24%, transparent);
  border-radius: 8px;
  padding: 8px 12px;
}
.sg-pr-hint {
  font-size: 13px;
  color: var(--st-ink-3);
}
.sg-pr-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.sg-pr-item {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 12px 16px;
  border-radius: 10px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}
.sg-pr-item-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
  flex-wrap: wrap;
}
.sg-pr-item-main {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  flex: 1 1 240px;
}
.sg-pr-item-title {
  display: flex;
  align-items: baseline;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}
.sg-pr-item-label {
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1.45;
  color: var(--st-ink);
  word-break: break-word;
}
.sg-pr-item-desc {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--st-ink-2);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  word-break: break-word;
}
.sg-pr-item-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  flex-shrink: 0;
}
.sg-pr-act-btn {
  flex: 0 0 auto;
  width: auto;
}
.sg-pr-copy-btn {
  color: var(--st-ink-2);
}
.sg-pr-detail-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 30px;
  padding: 0 8px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 12px;
  cursor: pointer;
  transition: color 0.15s ease, background-color 0.15s ease;
}
.sg-pr-detail-btn:hover {
  color: var(--st-ink);
  background: color-mix(in srgb, var(--st-ink) 6%, transparent);
}
.sg-pr-detail-chevron {
  transition: transform 0.16s ease;
}
.sg-pr-detail-chevron.is-open {
  transform: rotate(180deg);
}
.sg-pr-detail {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px 16px;
  margin: 0;
  padding-top: 12px;
  border-top: 1px dashed var(--st-line);
}
.sg-pr-detail-pair {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.sg-pr-detail-pair--wide {
  grid-column: 1 / -1;
}
.sg-pr-detail-pair dt {
  font-size: 11px;
  color: var(--st-ink-3);
}
.sg-pr-detail-pair dd {
  margin: 0;
  font-size: 12px;
  color: var(--st-ink-2);
  word-break: break-word;
}
.sg-pr-detail-path {
  word-break: break-all;
}
@media (max-width: 639px) {
  .sg-pr-refresh-btn {
    min-width: 36px;
    min-height: 36px;
    padding-left: 10px;
    padding-right: 10px;
  }
  .sg-pr-refresh-text {
    display: none;
  }
  .sg-pr-item {
    padding: 12px;
  }
  .sg-pr-item-row {
    align-items: flex-start;
    flex-direction: column;
  }
  .sg-pr-item-main {
    flex: 0 0 auto;
    width: 100%;
  }
  .sg-pr-item-actions {
    width: 100%;
    justify-content: flex-start;
  }
  .sg-pr-act-btn,
  .sg-pr-detail-btn {
    flex: 0 0 auto;
    width: auto;
    min-height: 36px;
  }
  .sg-pr-detail {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
</style>
