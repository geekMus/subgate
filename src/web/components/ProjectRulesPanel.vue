<script setup lang="ts">
// 项目规则面板：展示正式版（main）/ 测试版（dev）两套远程预设规则，支持刷新、行内加入/移除规则配置与复制相对路径。
import { computed, onMounted, ref } from "vue";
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
      <div class="min-w-0">
        <h2 class="st-card-title">{{ t("项目规则") }}</h2>
        <p class="st-card-meta">
          {{ t("正式版跟随 main，测试版跟随 dev；改规则不需要发版，测试版只在显式加入后生效。") }}
        </p>
      </div>
      <UiButton type="button" variant="quiet" size="sm" class="sg-pr-refresh-btn" :loading="refreshing" @click="refresh">
        {{ refreshing ? t("刷新中") : t("立即刷新") }}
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
        <span class="sg-pr-meta mono">{{ item.branch }}</span>
        <span class="sg-pr-meta">{{ t("更新于 {time}", { time: formatTime(item.fetchedAt) }) }}</span>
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
          <div class="sg-pr-item-main">
            <div class="sg-pr-item-title">
              <span class="sg-pr-item-label">{{ rule.label }}</span>
              <span v-if="isApplied(rule.id, item.channel)" class="sg-pr-badge is-used">
                {{ t("已使用") }}
              </span>
            </div>
            <span v-if="rule.description" class="sg-pr-item-desc">{{ rule.description }}</span>
            <div class="sg-pr-item-meta">
              <span class="sg-pr-item-path mono">{{ routePath(rule.id, item.channel) }}</span>
              <span class="sg-pr-item-sha mono">{{ shortSha(rule.sha256) }}</span>
            </div>
          </div>
          <div class="sg-pr-item-actions">
            <UiButton
              v-if="isApplied(rule.id, item.channel)"
              type="button"
              variant="danger-quiet"
              size="sm"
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
              :loading="busyKey === `${rule.id}:${item.channel}`"
              @click="toggleApply(rule.id, item.channel)"
            >
              {{ t("加入规则配置") }}
            </UiButton>
            <UiButton type="button" variant="quiet" size="sm" @click="copyLink(rule.id, item.channel)">
              {{ t("复制链接") }}
            </UiButton>
          </div>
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
  flex-wrap: wrap;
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
  padding: 6px 10px;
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
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  flex-wrap: wrap;
}
.sg-pr-item-main {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  flex: 1 1 220px;
}
.sg-pr-item-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}
.sg-pr-item-label {
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
  word-break: break-word;
}
.sg-pr-item-desc {
  font-size: 12px;
  color: var(--st-ink-2);
  word-break: break-word;
}
.sg-pr-item-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}
.sg-pr-item-path {
  font-size: 11.5px;
  color: var(--st-ink-3);
  word-break: break-all;
}
.sg-pr-item-sha {
  font-size: 11px;
  color: var(--st-ink-3);
}
.sg-pr-item-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  flex-shrink: 0;
}
@media (max-width: 639px) {
  .sg-pr-head {
    flex-direction: column;
    align-items: stretch;
  }
  .sg-pr-refresh-btn {
    min-height: 36px;
  }
  .sg-pr-item {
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
  .sg-pr-item-actions > * {
    flex: 1 1 auto;
    min-height: 36px;
  }
}
</style>
