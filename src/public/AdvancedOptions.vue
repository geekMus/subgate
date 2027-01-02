<script setup lang="ts">
import { ChevronDown, SlidersHorizontal } from "lucide-vue-next";
import { t } from "@shared/i18n";
import { computed } from "vue";
import { outputCapabilities, type ConverterForm } from "./converter";
import PubHelp from "./PubHelp.vue";
import PubTextarea from "./PubTextarea.vue";

const advancedOpen = defineModel<boolean>("open", { required: true });
const props = defineProps<{
  form: Readonly<ConverterForm>;
  advancedActiveCount: number;
  intervalError?: string;
  deviceIdSupported?: boolean;
}>();
const caps = computed(() => outputCapabilities(props.form, Boolean(props.deviceIdSupported)));
const emit = defineEmits<{ patch: [changes: Partial<ConverterForm>] }>();
</script>

<template>
  <div class="pub-advanced-wrap">
    <el-button
      text
      native-type="button"
      class="pub-adv-toggle"
      :aria-expanded="advancedOpen"
      aria-controls="advanced-panel"
      @click="advancedOpen = !advancedOpen"
    >
      <span class="pub-adv-toggle__icon" aria-hidden="true">
        <SlidersHorizontal />
      </span>
      <span class="pub-adv-toggle__copy">
        <strong class="pub-adv-toggle__title">{{ t("converter.advancedSettings") }}</strong>
        <small>{{ t("converter.filterNodesTuneConnectionParametersClient") }}</small>
      </span>
      <span class="pub-adv-toggle__action">
        <span v-if="advancedActiveCount > 0" class="pub-adv-toggle__badge">
          {{ t("converter.countItemChanged", { count: advancedActiveCount }) }}
        </span>
        <span class="pub-adv-toggle__label">{{ advancedOpen ? t("common.collapse") : t("common.expand") }}</span>
        <ChevronDown
          class="pub-adv-toggle__chevron"
          :class="{ 'is-open': advancedOpen }"
          aria-hidden="true"
        />
      </span>
    </el-button>

    <div
      class="pub-adv-reveal"
      :class="{ 'is-open': advancedOpen }"
      :inert="!advancedOpen"
      :aria-hidden="!advancedOpen"
    >
      <div id="advanced-panel" class="pub-adv-panel">
        <div class="pub-adv-groups">
          <section class="pub-adv-group" aria-labelledby="adv-group-nodes">
            <header class="pub-adv-group__head">
              <h2 id="adv-group-nodes">{{ t("converter.nodesNaming") }}</h2>
              <p>{{ t("converter.filterRenameNodesLeaveBlankKeep") }}</p>
            </header>
            <div class="pub-adv-fields">
              <div class="pub-field pub-field--compact">
                <div class="pub-field-label-row">
                  <label for="include-remarks">{{ t("converter.includeNodes") }}</label>
                  <PubHelp
                    :title="t('converter.includeNodes')"
                    :desc="t('converter.keepOnlyNodesWhoseNamesMatch')"
                    :example="t('converter.hongKong')"
                  />
                </div>
                <PubTextarea
                  id="include-remarks"
                  :model-value="form.includeRemarks" @update:model-value="emit('patch', { includeRemarks: $event })"
                  :rows="1"
                  class="pub-resizable-line"
                  :placeholder="t('converter.includePlaceholder')"
                  autocomplete="off"
                  spellcheck="false"
                  @keydown.enter.prevent
                />
              </div>
              <div class="pub-field pub-field--compact">
                <div class="pub-field-label-row">
                  <label for="exclude-remarks">{{ t("converter.excludeNodes") }}</label>
                  <PubHelp
                    :title="t('converter.excludeNodes')"
                    :desc="t('converter.excludeNodesWhoseNamesMatchRegex')"
                    :example="t('converter.expired')"
                  />
                </div>
                <PubTextarea
                  id="exclude-remarks"
                  :model-value="form.excludeRemarks" @update:model-value="emit('patch', { excludeRemarks: $event })"
                  :rows="1"
                  class="pub-resizable-line"
                  :placeholder="t('converter.excludePlaceholder')"
                  autocomplete="off"
                  spellcheck="false"
                  @keydown.enter.prevent
                />
              </div>
              <div class="pub-field pub-field--compact">
                <div class="pub-field-label-row">
                  <label for="rename">{{ t("advanced.nodeNaming") }}</label>
                  <PubHelp
                    :title="t('advanced.nodeNaming')"
                    :desc="t('advanced.renameNodesOriginalNewSeparateMultiple')"
                    :example="t('advanced.hongKongHk01JapanJp')"
                  />
                </div>
                <PubTextarea
                  id="rename"
                  :model-value="form.rename" @update:model-value="emit('patch', { rename: $event })"
                  :rows="1"
                  class="pub-resizable-line"
                  :placeholder="t('advanced.renamePlaceholder')"
                  autocomplete="off"
                  spellcheck="false"
                  @keydown.enter.prevent
                />
              </div>
              <div class="pub-field pub-field--compact">
                <div class="pub-field-label-row">
                  <label for="filename">{{ t("advanced.subscriptionName") }}</label>
                  <PubHelp
                    :title="t('advanced.subscriptionName')"
                    :desc="t('advanced.filenameHint')"
                    example="my-sub"
                  />
                </div>
                <PubTextarea
                  id="filename"
                  :model-value="form.filename" @update:model-value="emit('patch', { filename: $event })"
                  :rows="1"
                  class="pub-resizable-line"
                  :placeholder="t('advanced.leaveBlankUseSiteDefault')"
                  autocomplete="off"
                  spellcheck="false"
                  @keydown.enter.prevent
                />
              </div>
            </div>
            <div class="pub-option-grid">
              <div class="pub-option">
                <el-checkbox :disabled="!caps.list && !form.nodeList" :model-value="form.nodeList" @update:model-value="emit('patch', { nodeList: Boolean($event) })" class="pub-check">{{ t("advanced.outputNodeListOnly") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.outputNodeListOnly')"
                  :desc="caps.list ? t('advanced.generateOnlyNodeListWithoutProxy') : t('converter.listUnsupported')"
                  :example="t('advanced.ruleOutputExample')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.insert" @update:model-value="emit('patch', { insert: Boolean($event) })" class="pub-check">{{ t("advanced.insertDefaultNodes") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.insertDefaultNodes')"
                  :desc="t('advanced.prependServerDefinedNoticeNodesE')"
                  :example="t('advanced.keepRemainingTrafficExpiryNoticeNodes')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.sort" @update:model-value="emit('patch', { sort: Boolean($event) })" class="pub-check">{{ t("advanced.basicNodeSorting") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.basicNodeSorting')"
                  :desc="t('advanced.reSortNodesProxyGroupsName')"
                  :example="t('advanced.sortNodesAlphabeticallyRegion')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.fdn" @update:model-value="emit('patch', { fdn: Boolean($event) })" class="pub-check">{{ t("advanced.filterUnsupportedNodes") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.filterUnsupportedNodes')"
                  :desc="t('advanced.dropNodesUnsupportedCurrentClientAvoid')"
                  :example="t('advanced.unsupportedNodesHint')"
                />
              </div>
            </div>
          </section>

          <section class="pub-adv-group" aria-labelledby="adv-group-connection">
            <header class="pub-adv-group__head">
              <h2 id="adv-group-connection">{{ t("advanced.connectionSubscription") }}</h2>
              <p>{{ t("advanced.protocolSwitchesUpdateIntervalDeviceInfo") }}</p>
            </header>
            <div class="pub-option-grid">
              <div class="pub-option">
                <el-checkbox :model-value="form.udp" @update:model-value="emit('patch', { udp: Boolean($event) })" class="pub-check">{{ t("advanced.enableUdp") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.enableUdp')"
                  :desc="t('advanced.allowNodesForwardUdpTrafficUsually')"
                  :example="t('advanced.enableUdpHongKongNodesGaming')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.xudp" @update:model-value="emit('patch', { xudp: Boolean($event) })" class="pub-check">{{ t("advanced.enableXudp") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.enableXudp')"
                  :desc="t('advanced.enableXudpMultiplexingVlessVmessSimilar')"
                  :example="t('advanced.vlessNodesUdpGamingVoice')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.tfo" @update:model-value="emit('patch', { tfo: Boolean($event) })" class="pub-check">{{ t("advanced.enableTfo") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.enableTfo')"
                  :desc="t('advanced.enableTcpFastOpenShortenConnection')"
                  :example="t('advanced.enableServerSupportsTfo')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.tls13" @update:model-value="emit('patch', { tls13: Boolean($event) })" class="pub-check">{{ t("advanced.enableTls13") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.enableTls13')"
                  :desc="t('advanced.enableTls13NodesSupport')"
                  :example="t('advanced.enableNodeSupportsTls13')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.scv" @update:model-value="emit('patch', { scv: Boolean($event) })" class="pub-check">{{ t("advanced.skipCertificateVerification") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.skipCertificateVerification')"
                  :desc="t('advanced.ignoreTlsCertificateVerificationOnlyNodes')"
                  :example="t('advanced.tryNodesSelfSignedCertificatesFail')"
                />
              </div>
            </div>
            <div class="pub-adv-fields">
              <div class="pub-field pub-field--compact">
                <div class="pub-field-label-row">
                  <label for="interval">{{ t("advanced.updateInterval") }} <span class="pub-label-hint">{{ t("advanced.days") }}</span></label>
                  <PubHelp
                    :title="t('advanced.updateIntervalDays')"
                    :desc="t('advanced.subscriptionAutoUpdateIntervalDaysLeave')"
                    :example="t('advanced.dailyUpdate')"
                  />
                </div>
                <PubTextarea
                  id="interval"
                  :model-value="form.interval" @update:model-value="emit('patch', { interval: $event })"
                  :rows="1"
                  class="pub-resizable-line"
                  inputmode="numeric"
                  :class="{ 'is-invalid': intervalError }"
                  :aria-invalid="Boolean(intervalError)"
                  :placeholder="t('advanced.intervalPlaceholder')"
                  autocomplete="off"
                  spellcheck="false"
                  @keydown.enter.prevent
                />
                <el-text v-if="intervalError" type="danger" size="small" class="pub-error">
                  {{ intervalError }}
                </el-text>
              </div>
              <div v-if="caps.deviceId" class="pub-field pub-field--compact">
                <div class="pub-field-label-row">
                  <label for="devid">{{ t("advanced.remoteDevice") }}</label>
                  <PubHelp
                    :title="t('advanced.remoteDevice')"
                    :desc="t('advanced.onlyQuantumultXRemoteResourcesNeed')"
                    example="A1B2C3D4E5F6"
                  />
                </div>
                <PubTextarea
                  id="devid"
                  :model-value="form.devid" @update:model-value="emit('patch', { devid: $event })"
                  :rows="1"
                  class="pub-resizable-line"
                  :placeholder="t('advanced.devicePlaceholder')"
                  autocomplete="off"
                  spellcheck="false"
                  @keydown.enter.prevent
                />
              </div>
            </div>
          </section>

          <section class="pub-adv-group" aria-labelledby="adv-group-client">
            <header class="pub-adv-group__head">
              <h2 id="adv-group-client">{{ t("advanced.clientCompatibility") }}</h2>
              <p>{{ t("advanced.chooseCompatibilityOptionsClient") }}</p>
            </header>
            <div class="pub-option-grid pub-option-grid--client">
              <div class="pub-option">
                <el-checkbox :model-value="form.emoji" @update:model-value="emit('patch', { emoji: Boolean($event) })" class="pub-check">Emoji</el-checkbox>
                <PubHelp
                  title="Emoji"
                  :desc="t('advanced.prependRegionFlagEmojiNodeNames')"
                  :example="t('advanced.flagExample')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :disabled="!caps.rules" :model-value="caps.rules && form.expand" @update:model-value="emit('patch', { expand: Boolean($event) })" class="pub-check">{{ t("advanced.expandFullRules") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.expandFullRules')"
                  :desc="t('advanced.expandRemoteRulesetsIntoFullRules')"
                  :example="t('advanced.disabledClashUsesRuleProvider')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :model-value="form.appendType" @update:model-value="emit('patch', { appendType: Boolean($event) })" class="pub-check">{{ t("advanced.appendNodeType") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.appendNodeType')"
                  :desc="t('advanced.appendProtocolMarkerNodeNamesDistinguish')"
                  :example="t('advanced.nodeTypeExample')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :disabled="!caps.newName" :model-value="caps.newName && form.newName" @update:model-value="emit('patch', { newName: Boolean($event) })" class="pub-check">{{ t("advanced.newClashFieldNames") }}</el-checkbox>
                <PubHelp
                  :title="t('advanced.newClashFieldNames')"
                  :desc="t('advanced.useNewClashFieldNamesProxies')"
                  :example="t('advanced.keepEnabledMihomoClashVergeRev')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :disabled="!caps.clashDoh" :model-value="caps.clashDoh && form.clashDoh" @update:model-value="emit('patch', { clashDoh: Boolean($event) })" class="pub-check">Clash.DoH</el-checkbox>
                <PubHelp
                  title="Clash.DoH"
                  :desc="t('advanced.clashDohHint')"
                  :example="t('advanced.enableClashUsesDoHResolution')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :disabled="!caps.surgeDoh" :model-value="caps.surgeDoh && form.surgeDoh" @update:model-value="emit('patch', { surgeDoh: Boolean($event) })" class="pub-check">Surge.DoH</el-checkbox>
                <PubHelp
                  title="Surge.DoH"
                  :desc="t('converter.surgeDohHint')"
                  :example="t('converter.enableSurgeConfigUsesDoH')"
                />
              </div>
              <div class="pub-option">
                <el-checkbox :disabled="!caps.singboxIpv6" :model-value="caps.singboxIpv6 && form.singboxIpv6" @update:model-value="emit('patch', { singboxIpv6: Boolean($event) })" class="pub-check">Sing-Box IPv6</el-checkbox>
                <PubHelp
                  title="Sing-Box IPv6"
                  :desc="t('converter.allowSingBoxResolveConnectVia')"
                  :example="t('converter.enableSingBoxNodesHaveIpv6')"
                />
              </div>
            </div>
          </section>
        </div>
      </div>
    </div>
  </div>
</template>
