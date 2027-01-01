<script setup lang="ts">
import { t } from "@shared/i18n";
import {
  ArrowDown, ArrowUpRight, Ban, ChevronDown, ChevronRight, CornerUpLeft,
  GitFork, Link2Off, ListOrdered, Network, Regex, Route, Server, Unplug,
} from "lucide-vue-next";
import { computed, nextTick, ref, useId, useTemplateRef, watch } from "vue";
import { ruleTargetLabel } from "../../ruleCenterUi";
import UiCollapse from "../ui/UiCollapse.vue";
import UiScrollArea from "../ui/UiScrollArea.vue";
import RuleGroupType from "./RuleGroupType.vue";
import RuleGroupHelp from "./RuleGroupHelp.vue";
import { vRuleReveal } from "./ruleMotion";
import { pathToGroup, ruleKindLabel, type RoutingMap, type RoutingPath, type RoutingRule } from "./ruleRouting";

const props = defineProps<{
  map: RoutingMap;
  path: RoutingPath;
  match?: RoutingRule;
}>();
const emit = defineEmits<{
  choose: [path: RoutingPath];
  selectRule: [rule: RoutingRule];
}>();

const scroller = useTemplateRef("scroller");
const destination = useTemplateRef("destination");
const isFallback = computed(() => !!props.path.rule && props.path.rule === props.map.fallback);
const current = computed(() => props.path.targets.at(-1) ?? "");
const group = computed(() => props.map.groups.get(current.value));
const members = computed(() => (group.value?.members ?? []).map((member) => ({
  ...member,
  group: member.pattern ? undefined : props.map.groups.get(member.name),
  cycle: !member.pattern && props.path.targets.includes(member.name),
})));
const referencesId = useId();
const detail = ref<"rules" | "parents">("rules");
const expanded = ref(false);

function toggleReferences(key: "rules" | "parents") {
  expanded.value = !expanded.value || key !== detail.value;
  detail.value = key;
}

function terminalDetail(name: string) {
  return ruleTargetLabel(name) === name ? t("ruleEditor.noStaticGroup") : name;
}

watch(() => props.path, async (path) => {
  expanded.value = false;
  await nextTick();
  const area = scroller.value?.element;
  const target = destination.value;
  if (!area || !target || path.targets.length < 2) {
    scroller.value?.scrollToTop();
    return;
  }
  // Keep the next options in view while following a long chain of nested selectors.
  const top = area.getBoundingClientRect().top;
  const box = target.getBoundingClientRect();
  if (box.top < top || box.bottom > top + area.clientHeight) {
    area.scrollTop += box.top - top - 56;
  }
}, { immediate: true });
</script>

<template>
  <UiScrollArea ref="scroller" class="sg-route-canvas" :aria-label="t('ruleEditor.flowPath')">
    <div class="sg-route-board">
      <div class="sg-route-entry">
        <Route aria-hidden="true" />
        <strong>{{ t("ruleEditor.routingEntry") }}</strong>
        <span>{{ t("ruleEditor.matchInOrder", { count: map.rules.length }) }}</span>
      </div>
      <div class="sg-route-fork">
        <div class="sg-arm" :class="{ 'is-active': path.rule && !isFallback }">
          <span class="sg-arm-label">{{ t("ruleEditor.firstMatch") }}</span>
          <button
            type="button"
            class="sg-arm-node"
            :aria-pressed="!!path.rule && !isFallback"
            :disabled="!match"
            :title="match?.source || match?.name"
            @click="match && emit('selectRule', match)"
          >
            <template v-if="match">
              <span class="sg-arm-type">#{{ match.order }} · {{ ruleKindLabel(match.kind) }}</span>
              <strong>{{ match.name }}</strong>
            </template>
            <span v-else>{{ t("ruleEditor.noActiveRules") }}</span>
          </button>
        </div>
        <div class="sg-arm is-fallback" :class="{ 'is-active': isFallback }">
          <span class="sg-arm-label">{{ t("ruleEditor.noMatch") }}</span>
          <button
            type="button"
            class="sg-arm-node"
            :aria-pressed="isFallback"
            :disabled="!map.fallback"
            @click="map.fallback && emit('selectRule', map.fallback)"
          >
            <span class="sg-arm-type">{{ t("admin.fallbackRule") }}<template v-if="map.fallback"> · {{ map.fallback.name }}</template></span>
            <strong>{{ map.fallbackLabel }}</strong>
          </button>
        </div>
      </div>

      <div v-rule-reveal="JSON.stringify([path.rule?.order, path.targets])" class="sg-route-branch" :class="{ 'is-fallback': isFallback }">
        <div v-if="path.rule" class="sg-route-connector" aria-hidden="true" />
        <div v-else-if="current" class="sg-route-detached"><Unplug aria-hidden="true" />{{ t("ruleEditor.noRouteToGroup") }}</div>
        <div v-else class="sg-route-detached"><Link2Off aria-hidden="true" />{{ t("ruleEditor.noRoute") }}</div>

        <template v-for="(name, index) in path.targets.slice(0, -1)" :key="name">
          <button
            type="button"
            class="sg-route-hop"
            :title="t('ruleEditor.backToGroup', { name })"
            @click="emit('choose', { rule: path.rule, targets: path.targets.slice(0, index + 1) })"
          >
            <strong>{{ name }}</strong>
            <RuleGroupType :kind="map.groups.get(name)!.spec.kind" />
            <CornerUpLeft aria-hidden="true" />
          </button>
          <ArrowDown class="sg-route-arrow" aria-hidden="true" />
        </template>

        <div v-if="group" ref="destination" class="sg-route-destination">
          <div class="sg-route-group">
            <span class="st-head-icon st-head-icon--blue"><Network aria-hidden="true" /></span>
            <strong>{{ current }}</strong>
            <RuleGroupType :kind="group.spec.kind" />
            <RuleGroupHelp :include-relay="group.spec.kind === 'relay'" />
            <span v-if="group.spec.kind === 'select'" class="sg-route-option-count">
              {{ t("ruleEditor.groupMembers", { count: members.length }) }}
            </span>
            <span v-else-if="group.spec.interval" class="sg-route-option-count">
              {{ t("ruleEditor.probeInterval", { seconds: group.spec.interval }) }}
            </span>
          </div>
          <ul class="sg-route-members">
            <li v-if="!members.length"><span class="sg-route-leaf">{{ t("ruleEditor.noStaticMembers") }}</span></li>
            <li v-for="(member, index) in members" :key="index">
              <button
                v-if="member.group && !member.cycle"
                type="button"
                class="sg-route-member"
                @click="emit('choose', { rule: path.rule, targets: [...path.targets, member.name] })"
              >
                <strong>{{ member.name }}</strong>
                <RuleGroupType :kind="member.group.spec.kind" />
                <ChevronRight aria-hidden="true" />
              </button>
              <div v-else-if="member.pattern" class="sg-route-leaf is-pattern">
                <Server v-if="member.name === '.*'" aria-hidden="true" />
                <Regex v-else aria-hidden="true" />
                <span>{{ member.name === ".*" ? t("inspection.allNodes") : t("ruleEditor.nodeFilter") }}</span>
                <code class="mono">{{ member.name }}</code>
              </div>
              <div v-else class="sg-route-leaf" :data-target="member.name">
                <Ban v-if="member.name === 'REJECT' || member.name === 'REJECT-DROP'" aria-hidden="true" />
                <ArrowUpRight v-else aria-hidden="true" />
                <strong>{{ member.cycle ? member.name : ruleTargetLabel(member.name) }}</strong>
                <span>{{ member.cycle ? t("ruleEditor.cycle") : terminalDetail(member.name) }}</span>
              </div>
            </li>
          </ul>
          <div v-if="group.rules.length || group.parents.length" class="sg-route-links">
            <button
              v-if="group.rules.length"
              type="button"
              :aria-expanded="expanded && detail === 'rules'"
              :aria-controls="referencesId"
              @click="toggleReferences('rules')"
            >
              <ListOrdered aria-hidden="true" />{{ t("ruleEditor.relatedRules", { count: group.rules.length }) }}<ChevronDown aria-hidden="true" />
            </button>
            <button
              v-if="group.parents.length"
              type="button"
              :aria-expanded="expanded && detail === 'parents'"
              :aria-controls="referencesId"
              @click="toggleReferences('parents')"
            >
              <GitFork aria-hidden="true" />{{ t("ruleEditor.referencedBy", { count: group.parents.length }) }}<ChevronDown aria-hidden="true" />
            </button>
          </div>
          <UiCollapse :id="referencesId" :open="expanded">
            <div v-rule-reveal="detail" class="sg-route-refs">
              <template v-if="detail === 'rules'">
                <button v-for="rule in group.rules" :key="rule.order" type="button" @click="emit('selectRule', rule)">
                  <span class="mono">#{{ rule.order }}</span>{{ rule.name }}
                </button>
              </template>
              <template v-else>
                <button v-for="name in group.parents" :key="name" type="button" @click="emit('choose', pathToGroup(map.groups, name))">
                  {{ name }}<ChevronRight aria-hidden="true" />
                </button>
              </template>
            </div>
          </UiCollapse>
        </div>
        <div v-else-if="current" class="sg-route-leaf is-terminal" :data-target="current">
          <ArrowUpRight aria-hidden="true" /><strong>{{ ruleTargetLabel(current) }}</strong><span>{{ terminalDetail(current) }}</span>
        </div>
        <div v-else-if="path.rule" class="sg-route-detached">{{ t("inspection.notSet") }}</div>
      </div>
    </div>
  </UiScrollArea>
</template>

<style scoped>
.sg-route-canvas {
  grid-area: 1 / 2 / 3 / 3;
  container-type: inline-size;
  border-left: 1px solid var(--st-line);
  background-color: var(--st-bg-soft);
  background-image: radial-gradient(color-mix(in srgb, var(--st-line-2) 60%, transparent) .8px, transparent .9px);
  background-size: 18px 18px;
}
.sg-map.is-compact .sg-route-canvas {
  grid-area: 2 / 1;
  border-left: none;
  border-top: 1px solid var(--st-line);
}
.sg-route-board {
  --route-line: color-mix(in srgb, var(--st-line-2) 74%, var(--st-ink-3));
  --route-gap: 18px;
  --route-indent: 26px;
  --route-accent: var(--st-brand-text);
  --route-tint: var(--st-brand-soft);
  max-width: 740px;
  margin: auto;
  padding: 24px clamp(18px, 5cqw, 40px);
  overflow-wrap: anywhere;
}
.is-fallback { --route-accent: var(--st-warn); --route-tint: var(--st-warn-soft); }
.sg-route-board svg { flex: none; width: 15px; height: 15px; }
.sg-route-board strong { color: var(--st-ink); font-weight: 600; }
.sg-route-board button {
  transition: border-color var(--st-t-fast), background-color var(--st-t-fast), box-shadow var(--st-t);
}
.sg-route-board button:focus-visible { outline: 2px solid var(--st-brand); outline-offset: 1px; }
.sg-route-board button:disabled { cursor: default; }
.sg-route-entry,
.sg-route-group,
.sg-route-member,
.sg-route-hop,
.sg-route-leaf,
.sg-route-links,
.sg-route-refs,
.sg-route-links button,
.sg-route-refs button,
.sg-route-detached {
  display: flex;
  min-width: 0;
  align-items: center;
  gap: 8px;
}
.sg-route-entry, .sg-route-group, .sg-arm-node, .sg-route-hop, .sg-route-member, .sg-route-leaf {
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
  border-radius: var(--st-r-lg);
  text-align: left;
}
.sg-route-entry {
  position: relative;
  width: fit-content;
  margin: 0 auto 18px;
  padding: 10px 16px;
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
  font-size: 12px;
}
.sg-route-entry strong { color: inherit; font-size: 13px; white-space: nowrap; }
.sg-route-entry span { color: var(--st-ink-2); border-left: 1px solid var(--st-line); padding-left: 9px; }
.sg-route-entry::after {
  content: "";
  position: absolute;
  left: 50%;
  top: 100%;
  height: 19px;
  border-left: 1px solid var(--route-line);
}
.sg-route-fork { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); }
.sg-arm {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  color: var(--st-ink-3);
  padding: 9px calc(var(--route-gap) / 2) 0;
}
.sg-arm::before {
  content: "";
  position: absolute;
  top: 0;
  left: 50%;
  width: 50%;
  height: 10px;
  border-top: 1px solid var(--route-line);
  border-left: 1px solid var(--route-line);
  border-top-left-radius: 8px;
}
.sg-arm.is-fallback::before {
  left: 0;
  border-radius: 0 8px 0 0;
  border-left: none;
  border-right: 1px solid var(--route-line);
}
.sg-arm.is-active { --route-line: var(--route-accent); }
.sg-arm-label {
  color: var(--route-accent);
  font-size: 12px;
  font-weight: 550;
  text-align: center;
  padding: 2px 0 10px;
}
.sg-arm-label::after {
  content: "";
  position: absolute;
  top: 32px;
  left: calc(50% - 4px);
  border-inline: 4px solid transparent;
  border-top: 5px solid var(--route-line);
}
.sg-arm-node {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  width: 100%;
  min-height: 64px;
  gap: 4px;
  padding: 9px 10px;
  text-align: center;
  font-size: 13px;
}
.sg-arm-node strong { max-width: 100%; }
.sg-arm-type { font-size: 11.5px; color: var(--route-accent); }
.sg-arm-node[aria-pressed="true"] {
  border-color: var(--route-accent);
  background: linear-gradient(var(--route-tint), var(--route-tint)), var(--st-bg);
  box-shadow: 0 0 0 3px var(--route-tint);
}
.sg-route-connector {
  position: relative;
  height: 38px;
  margin: 0 25%;
  color: var(--route-accent);
}
.sg-route-connector::before {
  content: "";
  position: absolute;
  width: 50%;
  left: 0;
  top: 0;
  height: 50%;
  border: solid currentColor;
  border-width: 0 0 1px 1px;
  border-bottom-left-radius: 10px;
}
.is-fallback .sg-route-connector::before {
  left: 50%;
  border-width: 0 1px 1px 0;
  border-radius: 0 0 10px;
}
.sg-route-connector::after {
  content: "";
  position: absolute;
  left: calc(50% - 5px);
  top: calc(50% - 1px);
  width: 11px;
  height: calc(50% + 1px);
  background: currentColor;
  clip-path: polygon(45% 0, 55% 0, 55% 65%, 100% 65%, 50% 100%, 0 65%, 45% 65%);
}
.sg-route-detached {
  justify-content: center;
  margin: 24px auto 12px;
  font-size: 12px;
  color: var(--st-ink-3);
}
.sg-route-hop { margin: auto; padding: 7px 12px; max-width: 100%; }
.sg-route-hop svg, .sg-route-board .sg-route-arrow { color: var(--route-accent); }
.sg-route-board .sg-route-arrow { margin: 4px auto; }
.sg-route-destination { max-width: 520px; margin: auto; }
.sg-route-group {
  flex-wrap: wrap;
  border-color: color-mix(in srgb, var(--route-accent) 35%, var(--st-line));
  padding: 11px 14px;
  box-shadow: var(--st-shadow-2);
}
.sg-route-group strong { font-size: 14px; }
.sg-route-group .st-head-icon { width: 28px; height: 28px; color: var(--route-accent); background: var(--route-tint); border-color: transparent; }
.sg-route-option-count { margin-left: auto; font-size: 12px; color: var(--st-ink-3); }
.sg-route-members { padding-left: var(--route-indent); margin-left: var(--route-indent); }
.sg-route-members li {
  position: relative;
  padding-top: 10px;
}
.sg-route-members li::before, .sg-route-members li:not(:last-child)::after {
  content: "";
  position: absolute;
  left: calc(0px - var(--route-indent));
  width: var(--route-indent);
  height: calc(50% + 5px);
  top: 0;
  border-left: 1px solid var(--route-line);
  border-bottom: 1px solid var(--route-line);
  border-bottom-left-radius: 8px;
}
.sg-route-members li:not(:last-child)::after {
  height: 100%;
  border-bottom: none;
  border-radius: 0;
}
.sg-route-member, .sg-route-leaf {
  width: 100%;
  min-height: 42px;
  padding: 9px 12px;
  gap: 8px;
}
.sg-route-member strong, .sg-route-leaf strong { margin-right: auto; }
.sg-route-member svg { color: var(--st-ink-3); }
.sg-route-leaf { color: var(--st-ink-2); font-size: 12px; }
.sg-route-leaf.is-terminal { max-width: 360px; margin: auto; }
.sg-route-leaf[data-target="DIRECT"] { color: var(--st-teal); }
.sg-route-leaf[data-target="REJECT"], .sg-route-leaf[data-target="REJECT-DROP"] { color: var(--st-danger); }
.sg-route-leaf.is-pattern { color: var(--st-violet); flex-wrap: wrap; }
.sg-route-leaf code { overflow-wrap: anywhere; font-size: 12px; color: var(--st-ink-2); }
.sg-route-links, .sg-route-refs { flex-wrap: wrap; gap: 6px; }
.sg-route-links { margin-top: 14px; }
.sg-route-links button, .sg-route-refs button {
  gap: 5px;
  min-height: 32px;
  padding: 4px 8px;
  background: var(--st-bg);
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  font-size: 12px;
  text-align: left;
}
.sg-route-links button[aria-expanded="true"] { color: var(--st-brand-text); border-color: var(--st-brand-line); }
.sg-route-links .lucide-chevron-down { transition: transform var(--st-t) var(--st-ease); }
.sg-route-links button[aria-expanded="true"] .lucide-chevron-down { transform: rotate(180deg); }
.sg-route-refs { padding-top: 8px; }
.sg-route-refs span { color: var(--st-ink-3); }
@media (hover: hover) {
  .sg-route-board button:not(:disabled):hover { border-color: var(--route-accent); box-shadow: var(--st-shadow-2); }
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-route-links button, .sg-route-refs button, .sg-route-hop { min-height: 36px; }
}
@container (max-width: 480px) {
  .sg-route-board { --route-gap: 10px; --route-indent: 16px; padding: 16px 10px; }
  .sg-route-entry { padding: 9px; gap: 6px; }
  .sg-route-entry span { padding-left: 6px; }
  .sg-arm-node { font-size: 12px; padding-inline: 6px; }
  .sg-route-group, .sg-route-member, .sg-route-leaf { padding: 8px; gap: 6px; }
  .sg-route-links button { gap: 4px; padding-inline: 6px; }
  .sg-route-members { margin-left: 12px; }
}
@container (max-width: 360px) {
  .sg-route-links button > svg:first-child, .sg-route-group .st-head-icon { display: none; }
  .sg-route-group strong { font-size: 13px; }
}
@media (prefers-reduced-motion: reduce) {
  .sg-route-board button, .sg-route-links .lucide-chevron-down { transition: none; }
}
</style>
