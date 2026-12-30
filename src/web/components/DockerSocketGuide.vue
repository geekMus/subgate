<script setup lang="ts">
import { t } from "@shared/i18n";
import { ArrowRight } from "lucide-vue-next";
import CodeSnippetBar from "./ui/CodeSnippetBar.vue";

withDefaults(
  defineProps<{
    compact?: boolean;
    showNote?: boolean;
    embedded?: boolean;
  }>(),
  { compact: false, showNote: true, embedded: false },
);

const MOUNT_SNIPPET = "/var/run/docker.sock:/var/run/docker.sock:rw";
</script>

<template>
  <div
    class="st-socket-guide"
    :class="{ 'st-socket-guide--compact': compact, 'st-socket-guide--embedded': embedded }"
  >
    <div class="st-socket-guide-flow" role="group" :aria-label="t('docker.dockerSocketMountMapping')">
      <div class="st-socket-guide-cell">
        <span class="st-socket-guide-label">{{ t("docker.hostFile") }}</span>
        <code class="st-socket-guide-path">/var/run/docker.sock</code>
      </div>
      <span class="st-socket-guide-arrow" aria-hidden="true">
        <ArrowRight class="h-4 w-4" />
      </span>
      <div class="st-socket-guide-cell">
        <span class="st-socket-guide-label">{{ t("docker.containerPath") }}</span>
        <code class="st-socket-guide-path">/var/run/docker.sock</code>
      </div>
      <el-tag class="st-pill st-pill--warn st-socket-guide-rw">{{ t("docker.readWriteRw") }}</el-tag>
    </div>

    <CodeSnippetBar
      :value="MOUNT_SNIPPET"
      badge="VOLUME"
      language="shell"
    />

    <p v-if="showNote" class="st-socket-guide-note">
      {{ t("docker.selectReadWritePanelsStricterPermissions") }}<code class="mono">docker-compose.managed.yml</code>{{ t("docker.closingPeriod") }}
    </p>
  </div>
</template>

<style scoped>
.st-socket-guide {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  margin-top: 8px;
  padding: 10px;
  border: 1px solid var(--st-zone-line, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-zone-soft, var(--st-bg-soft)) 22%, var(--st-bg));
}
.st-socket-guide-flow {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr) auto;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.st-socket-guide-cell {
  min-width: 0;
  padding: 7px 9px;
  border: 1px solid var(--st-zone-line, var(--st-line));
  border-radius: 8px;
  background: var(--st-bg);
}
.st-socket-guide-label {
  display: block;
  color: var(--st-zone-muted, var(--st-ink-3));
  font-size: 11px;
  font-weight: 600;
  line-height: 1.3;
}
.st-socket-guide-path {
  display: block;
  margin-top: 2px;
  overflow-wrap: anywhere;
  color: var(--st-zone-ink, var(--st-ink));
  font-family: var(--st-font-mono);
  font-size: 11px;
  line-height: 1.4;
}
.st-socket-guide-arrow {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--st-zone-color, var(--st-brand));
  opacity: 0.7;
}
.st-socket-guide-rw {
  justify-self: end;
  white-space: nowrap;
}
.st-socket-guide-note {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}
.st-socket-guide-note code {
  color: var(--st-ink-2);
  font-size: 11px;
  overflow-wrap: anywhere;
}
.st-socket-guide--compact {
  margin-top: 0;
  padding: 10px;
}
.st-socket-guide--compact .st-socket-guide-cell {
  padding: 6px 8px;
}
.st-socket-guide--embedded {
  margin-top: 0;
  padding: 0;
  border: 0;
  background: transparent;
}
@media (max-width: 639px) {
  .st-socket-guide-flow {
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }
  .st-socket-guide-arrow {
    justify-self: center;
    transform: rotate(90deg);
  }
  .st-socket-guide-rw {
    justify-self: start;
  }
}
</style>
