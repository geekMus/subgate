<script setup lang="ts">
import { t } from "@shared/i18n";
import { FolderOpen, Globe, Network, Plus, RefreshCw, Trash2 } from "lucide-vue-next";
import { computed } from "vue";
import type { DockerNetworkDetail } from "@shared/types";
import { restartPolicies, restartPolicyOption, type DockerFormErrors, type DockerFormState } from "../converterDockerForm";
import UiButton from "./ui/UiButton.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiCheckbox from "./ui/UiCheckbox.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiTextarea from "./ui/UiTextarea.vue";

const props = withDefaults(
  defineProps<{
    form: DockerFormState;
    networks: string[];
    networkDetails?: DockerNetworkDetail[];
    loading?: boolean;
    defaultNetwork?: string;
    showPorts?: boolean;
    numbered?: boolean;
    errors?: DockerFormErrors;
  }>(),
  { loading: false, defaultNetwork: "", showPorts: true, numbered: false, errors: () => ({}) },
);

const emit = defineEmits<{
  refresh: [];
}>();

const networkOptions = computed(() => {
  const names = new Set(
    props.networks.filter((name) => name && name !== "host" && name !== "none"),
  );
  const options = [
    {
      value: "",
      label: props.defaultNetwork
        ? t("docker.autoDetectNetwork", { network: props.defaultNetwork })
        : t("docker.autoDetectDefault"),
    },
  ];
  for (const name of names) {
    options.push({ value: name, label: name });
  }
  if (props.form.network && !names.has(props.form.network)) {
    options.push({
      value: props.form.network,
      label: t("docker.networkCurrent", { network: props.form.network }),
    });
  }
  return options;
});

const protocolOptions = computed(() => [
  { value: "", label: t("docker.unspecified") },
  { value: "tcp", label: "TCP" },
  { value: "udp", label: "UDP" },
]);

const selectedRestartPolicy = computed(() => restartPolicyOption(props.form.restartPolicy));

const selectedNetworkDetail = computed(() => {
  const name = props.form.network || props.defaultNetwork;
  return props.networkDetails?.find((item) => item.name === name) ?? null;
});

const ipHint = computed(() => {
  const name = props.form.network || props.defaultNetwork;
  if (!name || name === "bridge") {
    return t("docker.bridgeNetworkHint");
  }
  const detail = selectedNetworkDetail.value;
  if (detail?.supportsStaticIp && detail.subnet) {
    const gateway = detail.gateway
      ? t("docker.gatewayGateway", { gateway: detail.gateway })
      : "";
    return t("docker.subnetSubnetGatewayLeaveBlankDocker", {
      subnet: detail.subnet,
      gateway,
    });
  }
  return t("docker.currentNetworkHasNoUsableIpv4");
});

function sectionTitle(step: number, title: string): string {
  return props.numbered ? `${step}. ${title}` : title;
}

function onNetworkChange(value: string) {
  props.form.network = value;
}

function addMount() {
  props.form.mounts.push({ source: "", target: "", readOnly: false });
}

function addPort() {
  props.form.ports.push({ hostIp: "", hostPort: "", containerPort: "", protocol: "" });
}
</script>

<template>
  <div class="st-docker-fields">
    <section class="st-form-section st-form-section--violet">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Network class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(3, t("docker.networkContainer")) }}</h3>
          <p class="st-form-section-desc">{{ t("docker.networkStaticIpRestartPolicy") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">{{ t("docker.dockerNetwork") }}</label>
              <el-button
                link
                class="st-link-btn"
                :disabled="loading"
                :aria-label="t('docker.refreshNetworkList')"
                @click="emit('refresh')"
              >
                <RefreshCw class="mr-1 h-3 w-3" :class="{ 'animate-spin': loading }" />
                {{ t("admin.refresh") }}
              </el-button>
            </div>
            <UiSelect
              :model-value="form.network"
              :options="networkOptions"
              :placeholder="defaultNetwork ? t('docker.autoDetectNetwork', { network: defaultNetwork }) : t('docker.autoDetectDefault')"
              :aria-label="t('docker.dockerNetwork')"
              :class="{ 'st-field-invalid': Boolean(errors.network) }"
              :aria-invalid="Boolean(errors.network)"
              @update:model-value="onNetworkChange"
            />
            <p v-if="errors.network" class="st-field-error" role="alert">{{ errors.network }}</p>
            <p v-else class="st-hint">{{ t("docker.leaveBlankAutoDetectCurrentNetwork") }}</p>
          </div>
          <div>
            <div class="st-docker-field-head">
              <label class="st-label">{{ t("docker.containerIpIpv4") }}</label>
            </div>
            <el-input
              v-model="form.ipAddress"
              :aria-label="t('docker.containerIpIpv4')"
              class="mono"
              :class="{ 'st-field-invalid': Boolean(errors.ipAddress) }"
              :aria-invalid="Boolean(errors.ipAddress)"
              :placeholder="t('docker.automaticAssignment')"
            />
            <p v-if="errors.ipAddress" class="st-field-error" role="alert">{{ errors.ipAddress }}</p>
            <p v-else class="st-hint">{{ ipHint }}</p>
          </div>
          <div class="min-w-0 sm:col-span-2 lg:col-span-1">
            <div class="st-docker-field-head">
              <label class="st-label">{{ t("docker.restartPolicy") }}</label>
            </div>
            <UiSelect
              :model-value="selectedRestartPolicy?.value ?? ''"
              :options="restartPolicies"
              :placeholder="t('docker.invalidRestartPolicy')"
              :aria-label="t('docker.restartPolicy')"
              :class="{ 'st-field-invalid': Boolean(errors.restartPolicy) }"
              :aria-invalid="Boolean(errors.restartPolicy)"
              @update:model-value="form.restartPolicy = $event"
            />
            <p v-if="errors.restartPolicy" class="st-field-error" role="alert">{{ errors.restartPolicy }}</p>
            <p v-else-if="selectedRestartPolicy" class="st-hint">{{ selectedRestartPolicy.hint }}</p>
          </div>
        </div>

        <div v-if="!showPorts" class="st-form-tip">
          <p class="st-hint !mt-0 !mb-0">
            {{ t("docker.containerInternalOnlyAddHostPort") }}
          </p>
        </div>
      </div>
    </section>

    <section class="st-form-section st-form-section--amber">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><FolderOpen class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(4, t("docker.mounts")) }}</h3>
          <p class="st-form-section-desc">{{ t("docker.hostPathVolumeContainerAbsolutePath") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="st-form-subblock-title">{{ t("docker.mountsConfigured") }}</span>
            <el-tag class="st-pill">{{ form.mounts.length }}</el-tag>
          </div>
          <UiButton variant="quiet" size="sm" @click="addMount">
            <Plus class="h-3.5 w-3.5" />
            {{ t("docker.addMount") }}
          </UiButton>
        </div>
        <p class="st-help">
          {{
            t(
              "docker.supportsHostAbsolutePathsNamedVolumes",
            )
          }}
        </p>
        <p v-if="errors.mounts" class="st-field-error" role="alert">{{ errors.mounts }}</p>
        <div v-if="form.mounts.length > 0" class="space-y-2">
          <div class="hidden gap-2 sm:grid sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto_auto]">
            <span class="st-label st-label--required">{{ t("docker.hostPathVolumeName") }}</span>
            <span class="st-label st-label--required">{{ t("docker.containerPathAbsolute") }}</span>
            <span class="st-label">{{ t("docker.readOnly") }}</span>
            <span></span>
          </div>
          <div
            v-for="(mount, index) in form.mounts"
            :key="index"
            class="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto_auto]"
          >
            <div class="min-w-0">
              <label class="st-label st-label--required mb-1 block text-[11px] sm:hidden">{{ t("docker.hostPathVolumeName") }}</label>
              <el-input
                v-model="mount.source"
                :aria-label="t('docker.hostPathVolumeName')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`mount.${index}.source`]) }"
                :aria-invalid="Boolean(errors[`mount.${index}.source`])"
              />
              <p v-if="errors[`mount.${index}.source`]" class="st-field-error" role="alert">
                {{ errors[`mount.${index}.source`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label st-label--required mb-1 block text-[11px] sm:hidden">{{ t("docker.containerPathAbsolute") }}</label>
              <el-input
                v-model="mount.target"
                :aria-label="t('docker.containerPathAbsolute')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`mount.${index}.target`]) }"
                :aria-invalid="Boolean(errors[`mount.${index}.target`])"
              />
              <p v-if="errors[`mount.${index}.target`]" class="st-field-error" role="alert">
                {{ errors[`mount.${index}.target`] }}
              </p>
            </div>
            <UiCheckbox
              class="sm:mt-1"
              :model-value="mount.readOnly"
              :label="t('docker.readOnly')"
              @update:model-value="mount.readOnly = $event"
            />
            <UiButton
              class="sm:mt-0.5"
              variant="ghost"
              size="sm"
              :title="t('docker.removeMount')"
              :aria-label="t('docker.removeMount')"
              @click="form.mounts.splice(index, 1)"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>{{ t("admin.remove") }}</span>
            </UiButton>
          </div>
          <p class="st-hint !mt-0 !mb-0">
            {{ t("docker.hostPathsDirectoriesDockerNamedVolumes") }}
          </p>
        </div>
        <p v-else class="st-hint !mt-0 !mb-0">{{ t("docker.noMountsHint") }}</p>
      </div>
    </section>

    <section v-if="showPorts" class="st-form-section st-form-section--rose">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Plus class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <div class="flex items-center gap-1">
            <h3 class="st-form-section-title">{{ t("docker.exposedMappedPorts") }}</h3>
            <UiHelpTip :title="t('docker.exposedMappedPorts')" :text="t('docker.portMappingHelp')" example="127.0.0.1:25510 → 25500/TCP" />
          </div>
          <p class="st-form-section-desc">{{ t("docker.setHostIpPortPublishMapping") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="st-form-subblock-title">{{ t("docker.mappingsConfigured") }}</span>
            <el-tag class="st-pill">{{ form.ports.length }}</el-tag>
          </div>
          <UiButton variant="quiet" size="sm" @click="addPort">
            <Plus class="h-3.5 w-3.5" />
            {{ t("docker.addPort") }}
          </UiButton>
        </div>
        <p v-if="errors.ports" class="st-field-error" role="alert">{{ errors.ports }}</p>
        <div v-if="form.ports.length > 0" class="space-y-2">
          <div class="hidden gap-2 sm:grid sm:grid-cols-[minmax(0,1fr)_92px_92px_150px_auto]">
            <span class="st-label">{{ t("docker.hostIpIpv4Ipv6") }}</span>
            <span class="st-label">{{ t("docker.hostPort") }}</span>
            <span class="st-label st-label--required">{{ t("admin.containerPort") }}</span>
            <span class="st-label">{{ t("admin.protocol") }}</span>
            <span></span>
          </div>
          <div
            v-for="(port, index) in form.ports"
            :key="index"
            class="grid grid-cols-2 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_92px_92px_150px_auto]"
          >
            <div class="col-span-2 min-w-0 sm:col-span-1">
              <label class="st-label mb-1 block text-[11px] sm:hidden">{{ t("docker.hostIpIpv4Ipv6") }}</label>
              <el-input
                v-model="port.hostIp"
                :aria-label="t('docker.hostIpIpv4Ipv6')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.hostIp`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.hostIp`])"
              />
              <p v-if="errors[`port.${index}.hostIp`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.hostIp`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">{{ t("docker.hostPort") }}</label>
              <el-input
                v-model="port.hostPort"
                :aria-label="t('docker.hostPort')"
                inputmode="numeric"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.hostPort`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.hostPort`])"
              />
              <p v-if="errors[`port.${index}.hostPort`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.hostPort`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label st-label--required mb-1 block text-[11px] sm:hidden">{{ t("admin.containerPort") }}</label>
              <el-input
                v-model="port.containerPort"
                :aria-label="t('admin.containerPort')"
                inputmode="numeric"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.containerPort`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.containerPort`])"
              />
              <p v-if="errors[`port.${index}.containerPort`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.containerPort`] }}
              </p>
            </div>
            <div class="min-w-0">
              <label class="st-label mb-1 block text-[11px] sm:hidden">{{ t("admin.protocol") }}</label>
              <UiSelect
                :model-value="port.protocol"
                :options="protocolOptions"
                :aria-label="t('docker.portProtocol')"
                :class="{ 'st-field-invalid': Boolean(errors[`port.${index}.protocol`]) }"
                :aria-invalid="Boolean(errors[`port.${index}.protocol`])"
                @update:model-value="port.protocol = $event"
              />
              <p v-if="errors[`port.${index}.protocol`]" class="st-field-error" role="alert">
                {{ errors[`port.${index}.protocol`] }}
              </p>
            </div>
            <div class="col-span-2 flex justify-end sm:col-span-1">
              <UiButton
                variant="ghost"
                size="sm"
                :title="t('docker.removePortMapping')"
                :aria-label="t('docker.removePortMapping')"
                @click="form.ports.splice(index, 1)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("admin.remove") }}</span>
              </UiButton>
            </div>
          </div>
          <p class="st-hint !mt-0 !mb-0">
            {{ t("docker.portMappingHint") }}
          </p>
        </div>
        <p v-else class="st-hint !mt-0 !mb-0">{{ t("docker.noPortMappingsConfiguredOnlyContainer") }}</p>
      </div>
    </section>

    <section class="st-form-section st-form-section--cyan">
      <header class="st-form-section-head">
        <span class="st-form-section-icon"><Globe class="h-3.5 w-3.5" /></span>
        <div class="st-form-section-copy">
          <h3 class="st-form-section-title">{{ sectionTitle(5, t("docker.dnsHosts")) }}</h3>
          <p class="st-form-section-desc">{{ t("docker.customDnsExtraHosts") }}</p>
        </div>
      </header>
      <div class="st-form-section-body">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div class="min-w-0">
            <div class="st-label st-label--help">
              {{ t("docker.dnsServers") }}
              <UiHelpTip :title="t('docker.dnsServers')" :text="t('docker.dnsHelp')" />
            </div>
            <UiTextarea
              v-model="form.dnsText"
              :placeholder="t('admin.ipPlaceholder')"
              :aria-label="t('docker.dnsServers')"
              :class="{ 'st-field-invalid': Boolean(errors.dns) }"
              :aria-invalid="Boolean(errors.dns)"
            />
            <p v-if="errors.dns" class="st-field-error" role="alert">{{ errors.dns }}</p>
            <p v-else class="st-hint">{{ t("docker.oneIpv4Ipv6AddressPerLine") }}</p>
          </div>
          <div class="min-w-0">
            <div class="st-label st-label--help">
              {{ t("docker.extraHosts") }}
              <UiHelpTip :title="t('docker.extraHosts')" :text="t('docker.hostsHelp')" example="api.example.test=192.0.2.10" />
            </div>
            <UiTextarea
              v-model="form.extraHostsText"
              :placeholder="t('docker.hostsPlaceholder')"
              :aria-label="t('docker.extraHosts')"
              :class="{ 'st-field-invalid': Boolean(errors.extraHosts) }"
              :aria-invalid="Boolean(errors.extraHosts)"
            />
            <p v-if="errors.extraHosts" class="st-field-error" role="alert">{{ errors.extraHosts }}</p>
            <p v-else class="st-hint">{{ t("docker.onePerLineHostIpFormat") }}</p>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.st-docker-fields {
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.st-docker-field-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 26px;
  margin-bottom: 2px;
}
.st-docker-field-head .st-label {
  margin-bottom: 0;
}
@media (max-width: 359px) {
  .st-docker-fields :deep(.el-select__placeholder) {
    font-size: 14px;
  }
}
</style>
