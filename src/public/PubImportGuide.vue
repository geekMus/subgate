<script setup lang="ts">
import { t } from "@shared/i18n";
import { BookOpen, Check, Copy } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { copyToClipboard } from "../web/clipboard";
import { useCopyFeedback } from "../web/composables/useCopyFeedback";

export type GuideClientKey = "clash" | "shadowrocket" | "singbox" | "surge";

interface GuideClientTab {
  key: GuideClientKey;
  label: string;
  steps: string[];
  tip: string;
}

const props = defineProps<{
  open: boolean;
  url?: string;
  initialClient?: string;
}>();

const emit = defineEmits<{
  (event: "update:open", value: boolean): void;
  (event: "notify", message: string, tone?: "ok" | "err" | "warn"): void;
}>();

function resolveInitialTab(hint?: string): GuideClientKey {
  const value = (hint ?? "").toLowerCase();
  if (value.includes("shadowrocket") || value === "mixed") return "shadowrocket";
  if (value.includes("singbox") || value.includes("sing-box")) return "singbox";
  if (value.includes("surge")) return "surge";
  return "clash";
}

const activeTab = ref<GuideClientKey>(resolveInitialTab(props.initialClient));
const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) {
      activeTab.value = resolveInitialTab(props.initialClient);
      clearCopyFeedback();
    }
  },
);

const dialogOpen = computed({
  get: () => props.open,
  set: (value: boolean) => emit("update:open", value),
});

const tabs = computed<GuideClientTab[]>(() => [
  {
    key: "clash",
    label: "Clash Verge / Stash",
    steps: [
      t("先复制上方生成的订阅短链或完整订阅链接。"),
      t("打开 Clash Verge Rev、Mihomo Party 或 Stash，进入「订阅 / Profiles」页面。"),
      t("点击「新建 / 导入」，粘贴订阅链接并保存更新即可启用。"),
    ],
    tip: t("如更新失败，请先在客户端里切换直连或检查系统代理设置。"),
  },
  {
    key: "shadowrocket",
    label: "Shadowrocket",
    steps: [
      t("先复制上方生成的订阅链接。"),
      t("打开 Shadowrocket（小火箭），点击首页右上角「+」按钮。"),
      t("将「类型」选为「Subscribe（订阅）」，在「URL」栏粘贴链接并点击右上角「完成」。"),
    ],
    tip: t("也可直接点击「扫码订阅」扫描页面二维码快速添加。"),
  },
  {
    key: "singbox",
    label: "sing-box",
    steps: [
      t("先复制上方生成的订阅链接（生成类型建议选择 Sing-Box）。"),
      t("打开 sing-box、Hiddify 或 Karing，进入「配置 / Profiles」页面并选择新建远程配置。"),
      t("粘贴订阅链接，设置名称与自动更新间隔后保存并切换启用。"),
    ],
    tip: t("不同客户端入口名称可能略有差异，均选择「远程订阅 / Remote Profile」即可。"),
  },
  {
    key: "surge",
    label: "Surge",
    steps: [
      t("先复制上方生成的订阅链接（生成类型建议选择 Surge 5 / 6）。"),
      t("打开 Surge，进入顶部或侧边的「配置管理 / Profiles」列表。"),
      t("选择「从 URL 下载配置（Download Profile from URL）」，粘贴链接并确认导入。"),
    ],
    tip: t("首次导入后建议在 Surge 内开启自动更新以保持节点与规则同步。"),
  },
]);

const currentGuide = computed(
  () => tabs.value.find((item) => item.key === activeTab.value) ?? tabs.value[0]!,
);

function onTabsKeydown(event: KeyboardEvent) {
  const keys = tabs.value.map((item) => item.key);
  const index = keys.indexOf(activeTab.value);
  let nextIndex = index;
  if (event.key === "ArrowRight" || event.key === "ArrowDown") {
    nextIndex = (index + 1) % keys.length;
  } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
    nextIndex = (index - 1 + keys.length) % keys.length;
  } else if (event.key === "Home") {
    nextIndex = 0;
  } else if (event.key === "End") {
    nextIndex = keys.length - 1;
  } else {
    return;
  }
  event.preventDefault();
  activeTab.value = keys[nextIndex]!;
}

async function copyGuideUrl() {
  const value = (props.url ?? "").trim();
  if (!value) return;
  try {
    await copyToClipboard(value);
    markCopied("guide");
    emit("notify", t("已复制订阅链接"));
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}
</script>

<template>
  <el-dialog
    v-model="dialogOpen"
    class="pub-dialog pub-guide-dialog"
    width="560px"
    align-center
    :title="t('手动导入指引')"
  >
    <p class="pub-dialog-desc">
      {{ t("若浏览器未能唤起本地客户端，可复制订阅链接按以下步骤手动导入。") }}
    </p>

    <div v-if="url" class="pub-guide-url-box">
      <output class="pub-guide-url-box__value" :aria-label="t('待导入订阅链接')" spellcheck="false">
        {{ url }}
      </output>
      <el-button
        size="small"
        class="pub-copy-btn pub-guide-url-box__btn"
        :class="{ 'is-copied': isCopied('guide') }"
        :icon="isCopied('guide') ? Check : Copy"
        @click="copyGuideUrl"
      >
        {{ isCopied("guide") ? t("已复制") : t("复制链接") }}
      </el-button>
    </div>

    <div
      class="pub-guide-tabs"
      role="tablist"
      :aria-label="t('选择客户端')"
      @keydown="onTabsKeydown"
    >
      <button
        v-for="tab in tabs"
        :id="`pub-guide-tab-${tab.key}`"
        :key="tab.key"
        type="button"
        role="tab"
        class="pub-guide-tab"
        :class="{ 'is-active': activeTab === tab.key }"
        :aria-selected="activeTab === tab.key"
        :aria-controls="`pub-guide-panel-${tab.key}`"
        :tabindex="activeTab === tab.key ? 0 : -1"
        @click="activeTab = tab.key"
      >
        {{ tab.label }}
      </button>
    </div>

    <div
      :id="`pub-guide-panel-${currentGuide.key}`"
      class="pub-guide-panel"
      role="tabpanel"
      :aria-labelledby="`pub-guide-tab-${currentGuide.key}`"
    >
      <ol class="pub-guide-steps">
        <li v-for="(step, idx) in currentGuide.steps" :key="idx" class="pub-guide-step">
          <span class="pub-guide-step__num" aria-hidden="true">{{ idx + 1 }}</span>
          <span class="pub-guide-step__text">{{ step }}</span>
        </li>
      </ol>
      <p class="pub-guide-tip">
        <BookOpen class="pub-guide-tip__icon" aria-hidden="true" />
        <span>{{ currentGuide.tip }}</span>
      </p>
    </div>

    <template #footer>
      <el-button type="primary" @click="dialogOpen = false">
        {{ t("我知道了") }}
      </el-button>
    </template>
  </el-dialog>
</template>
