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
      t("publicTools.copyGeneratedShortLinkFullSubscription"),
      t("publicTools.openClashVergeRevMihomoParty"),
      t("publicTools.clickNewImportPasteSubscriptionUrl"),
    ],
    tip: t("publicTools.ifUpdatingFailsTrySwitchingDirect"),
  },
  {
    key: "shadowrocket",
    label: "Shadowrocket",
    steps: [
      t("publicTools.copyGeneratedSubscriptionUrlAbove"),
      t("publicTools.openShadowrocketTapButtonTopRight"),
      t("publicTools.subscribeInstructions"),
    ],
    tip: t("publicTools.alsoScanQrCodePageSubscribe"),
  },
  {
    key: "singbox",
    label: "Sing-Box",
    steps: [
      t("publicTools.copyGeneratedSubscriptionUrlAboveSing"),
      t("publicTools.openSingBoxHiddifyKaringGo"),
      t("publicTools.pasteUrlSetNameAutoUpdate"),
    ],
    tip: t("publicTools.menuLabelsVarySlightlyClientChoose"),
  },
  {
    key: "surge",
    label: "Surge",
    steps: [
      t("publicTools.copyGeneratedSubscriptionUrlAboveSurge"),
      t("publicTools.openSurgeOpenProfilesListTop"),
      t("publicTools.chooseDownloadProfileUrlPasteLink"),
    ],
    tip: t("publicTools.enableAutoUpdateSurgeAfterImporting"),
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
    emit("notify", t("common.subscriptionUrlCopied"));
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}
</script>

<template>
  <el-dialog
    v-model="dialogOpen"
    class="pub-dialog pub-guide-dialog"
    width="560px"
    align-center
    :title="t('publicTools.manualImportGuide')"
  >
    <p class="pub-dialog-desc">
      {{ t("publicTools.ifBrowserCannotLaunchLocalClient") }}
    </p>

    <div v-if="url" class="pub-guide-url-box">
      <output class="pub-guide-url-box__value" :aria-label="t('publicTools.subscriptionUrlImport')" spellcheck="false">
        {{ url }}
      </output>
      <el-button
        size="small"
        class="pub-copy-btn pub-guide-url-box__btn"
        :class="{ 'is-copied': isCopied('guide') }"
        :icon="isCopied('guide') ? Check : Copy"
        @click="copyGuideUrl"
      >
        {{ isCopied("guide") ? t("common.copied") : t("common.copyLink") }}
      </el-button>
    </div>

    <div
      class="pub-guide-tabs"
      role="tablist"
      :aria-label="t('publicTools.chooseClient')"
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
        {{ t("publicTools.got") }}
      </el-button>
    </template>
  </el-dialog>
</template>
