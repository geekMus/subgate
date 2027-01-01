<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  CatalogEngine,
  ConverterInstanceView,
  ConverterSettingsView,
  ConverterTaskDetail,
  ConverterTaskSummary,
  DockerNetworkDetail,
  WeightSuggestionItem,
  WeightSuggestionsResponse,
} from "@shared/types";
import {
  Activity,
  ArrowRight,
  Boxes,
  Check,
  ChevronDown,
  CircleX,
  Copy,
  Download,
  FileText,
  Play,
  PlugZap,
  Plus,
  RefreshCw,
  Save,
  Server,
  Settings2,
  Square,
  Terminal,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { branding } from "../branding";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import {
  dockerFormFromConfig,
  emptyDockerForm,
  engineImageRepositories,
  engineImageRepository,
  imageMatchesEngine,
  parseEnvTextChecked,
  resolveEngineImage,
  restartPolicyOption,
  validateDockerForm,
  type DockerFormErrors,
  type DockerFormState,
} from "../converterDockerForm";
import {
  converterTaskActionLabel,
  converterTaskStatusClass,
  converterTaskStatusLabel,
  isConverterTaskActive,
} from "../converterTasks";
import { formatTime } from "../format";
import ConverterCardMenu from "./ConverterCardMenu.vue";
import ConverterDockerFields from "./ConverterDockerFields.vue";
import ConverterTaskCenter from "./ConverterTaskCenter.vue";
import DockerSocketGuide from "./DockerSocketGuide.vue";
import EmptyState from "./ui/EmptyState.vue";
import LogCodeViewer from "./ui/LogCodeViewer.vue";
import { parseRawLogLines } from "./ui/logCodeHighlight";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiConfirmPopover from "./ui/UiConfirmPopover.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiTextarea from "./ui/UiTextarea.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  refresh: [];
  dirtyChange: [dirty: boolean, count: number];
}>();

const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();
const LOGS_COPY_KEY = "converters-logs";

const loading = ref(true);
const ready = ref(false);
const loadError = ref("");
const busyKey = ref<string | null>(null);

const catalogEngines = ref<CatalogEngine[]>([]);
const instances = ref<ConverterInstanceView[]>([]);
const converterSettings = ref<ConverterSettingsView | null>(null);
const dockerUsesLocalEndpoint = computed(() =>
  /^(unix:\/\/|npipe:)/i.test(converterSettings.value?.dockerApiUrl ?? ""),
);
const detectedDockerApiUrl = computed(() => converterSettings.value?.detectedDockerApiUrl ?? "");
const dockerEndpointSourceLabel = computed(() => {
  switch (converterSettings.value?.dockerApiUrlSource) {
    case "detected":
      return t("converters.autoDetectedLocalSocket");
    case "saved":
      return t("converters.manualConfiguration");
    case "env":
      return t("converters.environmentVariables");
    default:
      return converterSettings.value?.dockerConfigured ? t("converters.currentConfiguration") : t("admin.notConfigured");
  }
});
const weight = ref<WeightSuggestionsResponse | null>(null);
const loadingWeight = ref(false);
const dockerNetworks = ref<string[]>([]);
const dockerNetworkDetails = ref<DockerNetworkDetail[]>([]);
const dockerResolvedNetwork = ref("");
const loadingDockerNetworks = ref(false);
let dockerNetworkRequestSeq = 0;
const dockerNetworksError = ref("");
const dockerConnectionOk = ref(false);
const mountGuideOpen = ref(false);
const dockerConnected = computed(
  () =>
    Boolean(converterSettings.value?.dockerConfigured) &&
    dockerConnectionOk.value &&
    !dockerNetworksError.value,
);
const dockerGateLabel = computed(() => {
  if (loadingDockerNetworks.value) return t("converters.checkingDockerConnection");
  if (converterSettings.value?.dockerConfigured) return t("converters.dockerNotConnected");
  return detectedDockerApiUrl.value ? t("converters.dockerNotConnected") : t("converters.waitingDockerSocketMount");
});
const dockerGatePillClass = computed(() =>
  !loadingDockerNetworks.value && converterSettings.value?.dockerConfigured
    ? "st-pill--danger"
    : "st-pill--warn",
);

function fallbackEngine(): CatalogEngine {
  return {
  id: "subconverter",
  name: "subconverter",
  description:
    t("converters.communityEngine"),
  driver: "docker",
  engine: "subconverter",
  protocol: "subconverter",
  image: "asdlokj1qpi23/subconverter:latest",
  imageRepository: "asdlokj1qpi23/subconverter",
  imageRepositories: ["asdlokj1qpi23/subconverter"],
  images: [
    {
      id: "latest",
      label: t("converters.communityEnhanced"),
      tag: "latest",
      image: "asdlokj1qpi23/subconverter:latest",
      description:
        t("converters.communityEnhancedV099Series"),
    },
  ],
  defaultPort: 25500,
  containerPort: 25500,
  healthPath: "/version",
  multiInstance: true,
  requiresImage: true,
  docsUrl: "https://hub.docker.com/r/asdlokj1qpi23/subconverter",
    tags: ["docker", t("converters.builtRecommended"), "subconverter"],
  };
}

const DRIVER_LABELS: Record<string, string> = {
  get docker() {
    return t("admin.dockerContainer");
  },
  get process() {
    return t("converters.managedProcessRemoved");
  },
};

function errMessage(err: unknown): string {
  return err instanceof Error ? err.message : t("common.unknownError");
}

function shortDigest(value: string): string {
  if (!value) return "—";
  const cleaned = value.replace(/^sha256:/, "");
  return cleaned.slice(0, 12);
}

function statusMeta(inst: ConverterInstanceView): { label: string; className: string } {
  if (inst.status === "running") return { label: t("admin.running"), className: "st-pill--ok" };
  if (inst.status === "stopped") return { label: t("admin.stopped"), className: "" };
  if (inst.status === "creating") return { label: t("converters.creating"), className: "st-pill--warn" };
  if (inst.status === "error") return { label: t("admin.error"), className: "st-pill--danger" };
  return { label: inst.status, className: "" };
}

function dockerConfigSummary(inst: ConverterInstanceView): string {
  const cfg = inst.dockerConfig;
  if (!cfg) return "";
  const parts: string[] = [];
  if (cfg.network) parts.push(t("converters.networkNetwork", { network: cfg.network }));
  if (cfg.ipAddress) parts.push("IP " + cfg.ipAddress);
  if (cfg.mounts.length > 0) parts.push(t("converters.mountsCount", { count: cfg.mounts.length }));
  if (cfg.ports.length > 0) parts.push(t("converters.portsCount", { count: cfg.ports.length }));
  if (cfg.dns.length > 0) parts.push("DNS " + cfg.dns.length);
  if (cfg.extraHosts.length > 0) parts.push("Hosts " + cfg.extraHosts.length);
  return parts.join(" · ");
}

async function loadWeight() {
  loadingWeight.value = true;
  try {
    weight.value = await api.weightSuggestions();
  } catch {
    weight.value = null;
  } finally {
    loadingWeight.value = false;
  }
}

async function loadAll() {
  loading.value = true;
  loadError.value = "";
  try {
    const [catalogRes, listRes] = await Promise.all([api.converterCatalog(), api.converters()]);
    catalogEngines.value = catalogRes.engines;
    instances.value = listRes.items;
    const settings = listRes.settings;
    converterSettings.value = {
      dockerApiUrl: settings.dockerApiUrl,
      dockerNetwork: settings.dockerNetwork,
      dockerConfigured: settings.dockerConfigured,
      autoUpdateCheckIntervalSec: 0,
      dockerApiUrlSource: settings.dockerApiUrlSource,
      detectedDockerApiUrl: settings.detectedDockerApiUrl,
    };
    if (listRes.settings.dockerConfigured) {
      await loadDockerNetworks();
    } else {
      dockerNetworks.value = [];
      dockerNetworkDetails.value = [];
      dockerResolvedNetwork.value = "";
      dockerNetworksError.value = "";
    }
    if (dockerConnected.value) {
      await loadWeight();
    } else {
      weight.value = null;
    }
    ready.value = true;
  } catch (err) {
    loadError.value = errMessage(err);
    if (ready.value) {
      emit("notify", t("converters.failedLoadConverterDataReason", { reason: loadError.value }), "err");
    }
  } finally {
    loading.value = false;
  }
}

async function reloadInstances() {
  try {
    const listRes = await api.converters();
    instances.value = listRes.items;
    converterSettings.value = converterSettings.value
      ? { ...converterSettings.value, ...listRes.settings }
      : null;
  } catch {
    // keep existing list
  }
}

// ---------------------------------------------------------------------------
// Operation tasks & live log console
// ---------------------------------------------------------------------------
const taskCenter = reactive({
  open: false,
  selectedId: null as number | null,
  tasks: [] as ConverterTaskSummary[],
  activeCount: 0,
  detail: null as ConverterTaskDetail | null,
  detailLoading: false,
});
let taskPollTimer: number | null = null;
let taskPolling = false;
let taskPollingDisposed = false;
let tasksInitialized = false;

const activeTaskList = computed(() => taskCenter.tasks.filter((task) => isConverterTaskActive(task)));
const primaryActiveTask = computed(() => activeTaskList.value[0] ?? null);
const runningInstances = computed(
  () => instances.value.filter((inst) => inst.status === "running").length,
);
const autoUpdateInstances = computed(
  () => instances.value.filter((inst) => inst.autoUpdate).length,
);

function activeTaskFor(instanceId: number | null | undefined): ConverterTaskSummary | null {
  if (instanceId == null) return null;
  return activeTaskList.value.find((task) => task.instanceId === instanceId) ?? null;
}

function isInstanceBusy(inst: ConverterInstanceView): boolean {
  return busyKey.value !== null || activeTaskFor(inst.id) !== null;
}

function hasActiveTaskAction(action: string): boolean {
  return activeTaskList.value.some((task) => task.action === action);
}

function rememberTask(task: ConverterTaskSummary) {
  const index = taskCenter.tasks.findIndex((item) => item.id === task.id);
  if (index >= 0) taskCenter.tasks.splice(index, 1, task);
  else taskCenter.tasks.unshift(task);
  taskCenter.activeCount = taskCenter.tasks.filter((item) => isConverterTaskActive(item)).length;
  taskCenter.selectedId = task.id;
}

function handleFinishedTasks(finished: ConverterTaskSummary[]) {
  let needsReload = false;
  for (const task of finished) {
    if (task.instanceId != null && (task.action === "update" || task.action === "check-update")) {
      delete updateReady[task.instanceId];
    }
    const ok = task.status === "success";
    const label = converterTaskActionLabel(task.action);
    emit(
      "notify",
      task.message || (ok ? t("converters.actionCompleted", { action: label }) : t("converters.actionFailed", { action: label })),
      ok ? "ok" : "err",
    );
    needsReload = true;
  }
  if (needsReload) {
    void loadAll();
    emit("refresh");
  }
}

async function fetchTaskList(silent = false) {
  try {
    const res = await api.converterTasks();
    const previous = new Map(taskCenter.tasks.map((task) => [task.id, task.status]));
    const finished: ConverterTaskSummary[] = [];
    if (tasksInitialized) {
      for (const task of res.tasks) {
        const before = previous.get(task.id);
        if (
          before &&
          isConverterTaskActive({ status: before }) &&
          !isConverterTaskActive(task)
        ) {
          finished.push(task);
        }
      }
    }
    taskCenter.tasks = res.tasks;
    taskCenter.activeCount = res.activeCount;
    if (!tasksInitialized) tasksInitialized = true;
    if (taskCenter.selectedId != null && !res.tasks.some((task) => task.id === taskCenter.selectedId)) {
      taskCenter.selectedId = res.tasks[0]?.id ?? null;
      taskCenter.detail = null;
    }
    if (finished.length > 0) handleFinishedTasks(finished);
  } catch {
    if (!silent) {
      // keep previous task list
    }
  }
}

let selectedTaskSeq = 0;

async function fetchSelectedTask(showLoading = false) {
  const id = taskCenter.selectedId;
  const seq = ++selectedTaskSeq;
  if (id == null) {
    taskCenter.detail = null;
    taskCenter.detailLoading = false;
    return;
  }
  if (showLoading) taskCenter.detailLoading = true;
  try {
    const res = await api.converterTask(id);
    if (seq === selectedTaskSeq && taskCenter.selectedId === id) taskCenter.detail = res.task;
  } catch {
    if (seq === selectedTaskSeq && taskCenter.selectedId === id && showLoading) {
      taskCenter.detail = null;
    }
  } finally {
    if (seq === selectedTaskSeq && taskCenter.selectedId === id) taskCenter.detailLoading = false;
  }
}

function shouldPollTasks() {
  return taskCenter.tasks.some((task) => isConverterTaskActive(task));
}

async function pollTasksTick() {
  if (taskPolling) return;
  if (document.hidden) {
    if (!taskPollingDisposed && shouldPollTasks()) scheduleTaskPolling(5000);
    return;
  }
  taskPolling = true;
  try {
    await fetchTaskList(true);
    await fetchSelectedTask(false);
  } finally {
    taskPolling = false;
  }
  if (!taskPollingDisposed && shouldPollTasks()) scheduleTaskPolling(1200);
}

function scheduleTaskPolling(delay = 1200) {
  if (taskPollingDisposed || taskPollTimer !== null || !shouldPollTasks()) return;
  taskPollTimer = window.setTimeout(() => {
    taskPollTimer = null;
    void pollTasksTick();
  }, delay);
}

async function refreshTaskCenter(manual = false) {
  if (manual) taskCenter.detailLoading = true;
  await fetchTaskList(false);
  await fetchSelectedTask(manual);
  if (manual) taskCenter.detailLoading = false;
  scheduleTaskPolling();
}

function openTaskCenter(taskId?: number | null) {
  if (taskId != null) {
    if (taskCenter.selectedId !== taskId) taskCenter.detail = null;
    taskCenter.selectedId = taskId;
  }
  taskCenter.open = true;
  void (async () => {
    await fetchTaskList(true);
    if (taskCenter.selectedId == null && taskCenter.tasks.length > 0) {
      taskCenter.selectedId = taskCenter.tasks[0]!.id;
    }
    await fetchSelectedTask(true);
    scheduleTaskPolling();
  })();
}

function handleVisibilityChange() {
  if (document.hidden || taskPollingDisposed || !shouldPollTasks()) return;
  if (taskPollTimer !== null) {
    window.clearTimeout(taskPollTimer);
    taskPollTimer = null;
  }
  scheduleTaskPolling(150);
}

function onTaskCenterOpenChange(open: boolean) {
  taskCenter.open = open;
  if (open) {
    void fetchTaskList(true);
    void fetchSelectedTask(true);
    scheduleTaskPolling();
  }
}

async function selectTask(taskId: number) {
  if (taskCenter.selectedId === taskId) return;
  taskCenter.selectedId = taskId;
  taskCenter.detail = null;
  await fetchSelectedTask(true);
}

async function startTrackedTask(task: ConverterTaskSummary) {
  rememberTask(task);
  taskCenter.open = true;
  taskCenter.detail = null;
  taskCenter.detailLoading = true;
  await fetchSelectedTask(true);
  scheduleTaskPolling(350);
}

async function initializeTasks() {
  await fetchTaskList(true);
  if (taskCenter.selectedId == null && taskCenter.tasks.length > 0) {
    taskCenter.selectedId = taskCenter.tasks[0]!.id;
  }
  scheduleTaskPolling();
}

// ---------------------------------------------------------------------------
// Docker settings
// ---------------------------------------------------------------------------
async function loadDockerNetworks() {
  const seq = ++dockerNetworkRequestSeq;
  loadingDockerNetworks.value = true;
  dockerNetworksError.value = "";
  try {
    const res = await api.converterDockerNetworks();
    if (seq !== dockerNetworkRequestSeq) return;
    dockerNetworks.value = res.ok ? (res.networks ?? []) : [];
    dockerNetworkDetails.value = res.ok ? (res.details ?? []) : [];
    dockerResolvedNetwork.value = res.ok ? (res.resolvedNetwork ?? "") : "";
    dockerConnectionOk.value = Boolean(res.ok);
    if (!res.ok) dockerNetworksError.value = res.error ?? t("converters.failedLoadDockerNetworks");
  } catch (err) {
    if (seq !== dockerNetworkRequestSeq) return;
    dockerNetworks.value = [];
    dockerNetworkDetails.value = [];
    dockerResolvedNetwork.value = "";
    dockerConnectionOk.value = false;
    dockerNetworksError.value = errMessage(err);
  } finally {
    if (seq === dockerNetworkRequestSeq) loadingDockerNetworks.value = false;
  }
}

// ---------------------------------------------------------------------------
// Install modal
// ---------------------------------------------------------------------------
const installModal = reactive({
  open: false,
  name: "",
  engine: "subconverter",
  imagePreset: "latest",
  customImage: "",
  port: 25500,
  envText: "",
  autoUpdate: false,
  updateIntervalSec: 3600,
  submitting: false,
  error: "",
});
const installDockerForm = reactive<DockerFormState>(emptyDockerForm());
const installErrors = reactive<DockerFormErrors>({});

const DOCKER_ERROR_KEYS = new Set(["network", "ipAddress", "restartPolicy", "mounts", "ports", "dns", "extraHosts"]);

function isDockerErrorKey(key: string): boolean {
  return DOCKER_ERROR_KEYS.has(key) || /^(mount|port)\.\d+\./.test(key);
}

function replaceErrors(target: DockerFormErrors, next: DockerFormErrors) {
  for (const key of Object.keys(target)) delete target[key];
  Object.assign(target, next);
}

function clearDockerErrors(target: DockerFormErrors) {
  for (const key of Object.keys(target)) {
    if (isDockerErrorKey(key)) delete target[key];
  }
}

async function scrollToFieldError(formId: string) {
  await nextTick();
  const form = document.getElementById(formId);
  if (!form) return;
  const target = form.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

async function scrollFormToTop(formId: string) {
  await nextTick();
  const form = document.getElementById(formId);
  form?.closest<HTMLElement>(".st-dialog-body")?.scrollTo({ top: 0, behavior: "smooth" });
}

function serverFieldError(message: string, mode: "install" | "config"): string | null {
  if (mode === "install") {
    if (/实例名称|同名.*实例|实例.*已存在/.test(message)) return "name";
    if (/镜像/.test(message)) return "image";
    if (/环境变量/.test(message)) return "envText";
    if (/容器端口|端口需在/.test(message)) return "port";
  }
  if (/容器 IP|固定容器 IP|bridge 网络|子网/.test(message)) return "ipAddress";
  if (/DNS/.test(message)) return "dns";
  if (/额外 Hosts/.test(message)) return "extraHosts";
  if (/端口映射/.test(message)) return "ports";
  if (/挂载/.test(message)) return "mounts";
  if (/Docker 网络|网络名称|host 或 none/.test(message)) return "network";
  if (/重启策略|restart policy/i.test(message)) return "restartPolicy";
  return null;
}

const installEngines = computed(() =>
  catalogEngines.value.length > 0 ? catalogEngines.value : [fallbackEngine()],
);
const installEngineOptions = computed(() =>
  installEngines.value.map((entry) => ({ value: entry.id, label: entry.name })),
);
const selectedInstallEngine = computed(
  () =>
    installEngines.value.find((entry) => entry.id === installModal.engine) ??
    installEngines.value[0] ??
    fallbackEngine(),
);
const installImageOptions = computed(() => {
  const images = selectedInstallEngine.value.images ?? [];
  return [
    ...images.map((image) => ({
    value: image.id,
    label: t("converters.labelTag", { label: image.label, tag: image.tag }),
  })),
    { value: "custom", label: t("converters.customImageTag") },
  ];
});
const installImageRepository = computed(() => engineImageRepository(selectedInstallEngine.value));
const installImageRepositories = computed(() =>
  engineImageRepositories(selectedInstallEngine.value),
);
const installResolvedImage = computed(() =>
  resolveEngineImage(selectedInstallEngine.value, installModal.imagePreset, installModal.customImage),
);

function applyEngineDefaults(engineId = installModal.engine) {
  const entry =
    installEngines.value.find((item) => item.id === engineId) ??
    installEngines.value[0] ??
    fallbackEngine();
  installModal.engine = entry.id;
  installModal.port = entry.defaultPort || 25500;
  installModal.imagePreset = entry.images?.[0]?.id ?? "latest";
  installModal.customImage = "";
}

function onInstallEngineChange(value: string) {
  installModal.engine = value;
  applyEngineDefaults(value);
  replaceErrors(installErrors, {});
  installModal.error = "";
}

function openInstall() {
  Object.assign(installModal, {
    open: true,
    name: "",
    engine: "subconverter",
    imagePreset: "latest",
    customImage: "",
    port: 25500,
    envText: "",
    autoUpdate: false,
    updateIntervalSec: 3600,
    submitting: false,
    error: "",
  });
  replaceErrors(installErrors, {});
  Object.assign(installDockerForm, emptyDockerForm());
  applyEngineDefaults("subconverter");
  void loadDockerNetworks();
}

watch(() => installModal.name, () => {
  delete installErrors.name;
  installModal.error = "";
});
watch(() => installModal.port, () => {
  delete installErrors.port;
  installModal.error = "";
});
watch([() => installModal.imagePreset, () => installModal.customImage], () => {
  delete installErrors.image;
  installModal.error = "";
});
watch(() => installModal.envText, () => {
  delete installErrors.envText;
  installModal.error = "";
});
watch([() => installModal.autoUpdate, () => installModal.updateIntervalSec], () => {
  delete installErrors.updateIntervalSec;
});
watch(
  installDockerForm,
  () => {
    clearDockerErrors(installErrors);
    installModal.error = "";
  },
  { deep: true },
);

async function submitInstall() {
  if (installModal.submitting) return;
  installModal.error = "";
  const errors: DockerFormErrors = {};
  const name = installModal.name.trim();
  if (!name) {
    errors.name = t("converters.enterInstanceName");
  } else if (name.length < 2 || name.length > 40) {
    errors.name = t("converters.instanceNameMust240Characters");
  } else if (!/^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(name)) {
    errors.name = t("converters.instanceNamesMayContainOnlyLetters");
  }
  const port = Number(installModal.port);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    errors.port = t("admin.containerPortMustInteger165535");
  }
  const resolvedImage = installResolvedImage.value.trim();
  if (!resolvedImage) {
    errors.image = installModal.imagePreset === "custom" ? t("converters.enterCustomImageTag") : t("converters.selectImage");
  } else if (
    resolvedImage.length > 255 ||
    !/^[A-Za-z0-9._\-/@:]+$/.test(resolvedImage) ||
    resolvedImage.includes("..")
  ) {
    errors.image = t("converters.invalidImageUrlFormat");
  } else if (!imageMatchesEngine(selectedInstallEngine.value, resolvedImage)) {
    errors.image = t("converters.allowedRepositories", {
      repos: installImageRepositories.value.join(t("admin.listSeparator")),
    });
  }
  const envResult = parseEnvTextChecked(installModal.envText);
  if (envResult.error) errors.envText = envResult.error;
  if (installModal.autoUpdate) {
    const interval = Number(installModal.updateIntervalSec);
    if (!Number.isInteger(interval) || interval < 60 || interval > 86400) {
      errors.updateIntervalSec = t("converters.checkIntervalMustInteger6086400");
    }
  }
  const dockerResult = validateDockerForm(installDockerForm);
  Object.assign(errors, dockerResult.errors);
  replaceErrors(installErrors, errors);
  if (Object.keys(errors).length > 0 || !dockerResult.config) {
    await scrollToFieldError("converter-install-form");
    return;
  }
  const payload: Record<string, unknown> = {
    name,
    engine: installModal.engine,
    driver: "docker",
    image: resolvedImage,
    port,
    env: envResult.env,
    dockerConfig: dockerResult.config,
    autoUpdate: installModal.autoUpdate,
    updateIntervalSec: installModal.autoUpdate ? Number(installModal.updateIntervalSec) : 3600,
  };
  installModal.submitting = true;
  try {
    const res = await api.installConverterAsync(payload as never);
    installModal.open = false;
    await startTrackedTask(res.task);
  } catch (err) {
    const message = errMessage(err);
    await reloadInstances();
    emit("refresh");
    const field = serverFieldError(message, "install");
    if (field) {
      installErrors[field] = message;
      await scrollToFieldError("converter-install-form");
    } else {
      installModal.error = message;
      await scrollFormToTop("converter-install-form");
    }
  } finally {
    installModal.submitting = false;
  }
}

// ---------------------------------------------------------------------------
// Instance actions
// ---------------------------------------------------------------------------
const deleting = ref(false);
/** 已确认存在新版本的实例：再次点击「更新」时先弹出按钮级确认层。 */
const updateReady = reactive<Record<number, { current: string; latest: string }>>({});
const logsDialog = reactive({
  open: false,
  title: "",
  text: "",
  error: "",
  loading: false,
  instanceId: null as number | null,
});

const containerLogLines = computed(() => parseRawLogLines(logsDialog.text));

async function instanceAction(inst: ConverterInstanceView, action: string) {
  const key = inst.id + ":" + action;
  if (busyKey.value) return;
  busyKey.value = key;
  const labels: Record<string, string> = {
    start: t("converters.start"),
    stop: t("converters.stop"),
    restart: t("converters.restart"),
    update: t("converters.update"),
    rollback: t("converters.rollback"),
  };
  try {
    let res;
    if (action === "start") res = await api.startConverterAsync(inst.id);
    else if (action === "stop") res = await api.stopConverterAsync(inst.id);
    else if (action === "restart") res = await api.restartConverterAsync(inst.id);
    else if (action === "update") res = await api.updateConverterAsync(inst.id);
    else res = await api.rollbackConverterAsync(inst.id);
    await startTrackedTask(res.task);
  } catch (err) {
    emit(
      "notify",
      t("converters.failedSubmitActionInstanceNameReason", {
        name: inst.name,
        action: labels[action] ?? t("admin.actions"),
        reason: errMessage(err),
      }),
      "err",
    );
    await reloadInstances();
  } finally {
    busyKey.value = null;
  }
}

async function toggleAutoUpdate(inst: ConverterInstanceView) {
  const key = "auto:" + inst.id;
  if (busyKey.value) return;
  busyKey.value = key;
  try {
    await api.patchConverter(inst.id, { autoUpdate: !inst.autoUpdate });
    emit(
      "notify",
      inst.autoUpdate
        ? t("converters.disabledAutoUpdateInstanceName", { name: inst.name })
        : t("converters.enabledAutoUpdateInstanceName", { name: inst.name }),
      "ok",
    );
    await reloadInstances();
  } catch (err) {
    emit("notify", t("converters.failedChangeAutoUpdateReason", { reason: errMessage(err) }), "err");
  } finally {
    busyKey.value = null;
  }
}

function onIntervalChange(inst: ConverterInstanceView, value: number | undefined) {
  void changeInterval(inst, value);
}

async function changeInterval(inst: ConverterInstanceView, value: number | undefined) {
  const raw = Number(value);
  const interval = Math.min(86400, Math.max(60, Math.round(raw || 3600)));
  if (interval === inst.updateIntervalSec) return;
  try {
    await api.patchConverter(inst.id, { updateIntervalSec: interval });
    emit("notify", t("converters.checkIntervalUpdatedSecondsSeconds", { seconds: interval }), "ok");
    await reloadInstances();
  } catch (err) {
    emit("notify", t("converters.failedChangeCheckIntervalReason", { reason: errMessage(err) }), "err");
  }
}

async function loadLogs(instanceId: number) {
  logsDialog.loading = true;
  logsDialog.error = "";
  try {
    const res = await api.converterLogs(instanceId, 300);
    logsDialog.text = res.logs || "";
  } catch (err) {
    logsDialog.text = "";
    logsDialog.error = t("converters.failedReadLogsReason", { reason: errMessage(err) });
  } finally {
    logsDialog.loading = false;
  }
}

function viewLogs(inst: ConverterInstanceView) {
  clearCopyFeedback();
  logsDialog.open = true;
  logsDialog.title = t("converters.containerLogsName", { name: inst.name });
  logsDialog.instanceId = inst.id;
  logsDialog.text = "";
  logsDialog.error = "";
  void loadLogs(inst.id);
}

function refreshLogs() {
  if (logsDialog.instanceId != null) void loadLogs(logsDialog.instanceId);
}

async function copyLogs() {
  if (!logsDialog.text) return;
  try {
    await copyToClipboard(logsDialog.text);
    markCopied(LOGS_COPY_KEY);
    emit("notify", t("converters.logsCopiedClipboard"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

async function confirmDeleteInstance(inst: ConverterInstanceView) {
  if (deleting.value) return;
  deleting.value = true;
  try {
    const res = await api.deleteConverterAsync(inst.id);
    delete updateReady[inst.id];
    await startTrackedTask(res.task);
  } catch (err) {
    emit("notify", t("converters.uninstallFailedReason", { reason: errMessage(err) }), "err");
  } finally {
    deleting.value = false;
  }
}

// 「更新」按钮：默认先查更新；发现新版本后再次点击才在按钮处弹出确认层。
function isCheckingUpdate(inst: ConverterInstanceView): boolean {
  return busyKey.value === `${inst.id}:check`;
}

function updateConfirmText(inst: ConverterInstanceView): string {
  const ready = updateReady[inst.id];
  const current = ready ? shortDigest(ready.current) : "";
  const latest = ready ? shortDigest(ready.latest) : "";
  if (current && latest && current !== "—" && latest !== "—") {
    return t("converters.newVersionFoundCurrentLatestUpdate", {
      current,
      latest,
      name: inst.name,
    });
  }
  return t("converters.updateInstanceNameInstanceRestartsDuring", { name: inst.name });
}

async function requestInstanceUpdate(inst: ConverterInstanceView) {
  if (busyKey.value) return;
  busyKey.value = `${inst.id}:check`;
  try {
    const res = await api.checkConverterUpdate(inst.id);
    await reloadInstances();
    if (res.updateAvailable) {
      updateReady[inst.id] = { current: res.current ?? inst.currentDigest, latest: res.latest ?? "" };
      const latest = res.latest ? shortDigest(res.latest) : "";
      emit(
        "notify",
        latest
          ? t("converters.newVersionVersionFoundClickUpdate", { version: latest })
          : t("converters.newVersionFoundClickUpdateAgain"),
        "ok",
      );
    } else {
      delete updateReady[inst.id];
      emit("notify", t("converters.instanceNameAlreadyUpDate", { name: inst.name }), "ok");
    }
  } catch (err) {
    delete updateReady[inst.id];
    emit("notify", t("converters.failedCheckUpdatesReason", { reason: errMessage(err) }), "err");
  } finally {
    busyKey.value = null;
  }
}

async function confirmInstanceUpdate(inst: ConverterInstanceView) {
  delete updateReady[inst.id];
  await instanceAction(inst, "update");
}

async function runAutoUpdate() {
  if (busyKey.value) return;
  busyKey.value = "auto-update";
  try {
    const res = await api.runConverterAutoUpdateAsync();
    await startTrackedTask(res.task);
  } catch (err) {
    emit("notify", t("converters.failedCheckAutoUpdatesReason", { reason: errMessage(err) }), "err");
  } finally {
    busyKey.value = null;
  }
}

// ---------------------------------------------------------------------------
// Container config modal (Docker driver)
// ---------------------------------------------------------------------------
const configModal = reactive({
  open: false,
  id: 0,
  name: "",
  submitting: false,
  error: "",
});
const configDockerForm = reactive<DockerFormState>(emptyDockerForm());
const configErrors = reactive<DockerFormErrors>({});
const configHint = computed(() => {
  const instance = instances.value.find((item) => item.id === configModal.id);
  return instance?.containerId && instance.status !== "stopped"
    ? t("converters.recreateHint")
    : t("converters.nextStartHint");
});

watch(
  configDockerForm,
  () => {
    clearDockerErrors(configErrors);
    configModal.error = "";
  },
  { deep: true },
);

function openConfig(inst: ConverterInstanceView) {
  if (inst.driver !== "docker") return;
  configModal.open = true;
  configModal.id = inst.id;
  configModal.name = inst.name;
  configModal.submitting = false;
  configModal.error = "";
  replaceErrors(configErrors, {});
  Object.assign(configDockerForm, dockerFormFromConfig(inst.dockerConfig));
  void loadDockerNetworks();
}

async function submitConfig() {
  if (configModal.submitting) return;
  configModal.error = "";
  const result = validateDockerForm(configDockerForm);
  replaceErrors(configErrors, result.errors);
  if (!result.config) {
    await scrollToFieldError("converter-config-form");
    return;
  }
  configModal.submitting = true;
  try {
    const res = await api.patchConverterAsync(configModal.id, { dockerConfig: result.config });
    configModal.open = false;
    await startTrackedTask(res.task);
  } catch (err) {
    const message = errMessage(err);
    await reloadInstances();
    emit("refresh");
    const field = serverFieldError(message, "config");
    if (field) {
      configErrors[field] = message;
      await scrollToFieldError("converter-config-form");
    } else {
      configModal.error = message;
      await scrollFormToTop("converter-config-form");
    }
  } finally {
    configModal.submitting = false;
  }
}

// ---------------------------------------------------------------------------
// Weight suggestions
// ---------------------------------------------------------------------------
async function applyWeight(item: WeightSuggestionItem) {
  const key = "weight:" + item.backendId;
  if (busyKey.value) return;
  busyKey.value = key;
  try {
    await api.updateBackend(item.backendId, { weight: item.suggestedWeight });
    emit(
      "notify",
      t("converters.backendNameWeightSetWeight", { name: item.name, weight: item.suggestedWeight }),
      "ok",
    );
    await loadWeight();
    emit("refresh");
  } catch (err) {
    emit("notify", t("converters.failedApplyWeightSuggestionReason", { reason: errMessage(err) }), "err");
  } finally {
    busyKey.value = null;
  }
}

async function refreshWeight() {
  await loadWeight();
  emit("notify", t("converters.weightSuggestionsRefreshed"), "ok");
}

onMounted(() => {
  document.addEventListener("visibilitychange", handleVisibilityChange);
  void loadAll();
  void initializeTasks();
});

onBeforeUnmount(() => {
  taskPollingDisposed = true;
  document.removeEventListener("visibilitychange", handleVisibilityChange);
  if (taskPollTimer !== null) {
    window.clearTimeout(taskPollTimer);
    taskPollTimer = null;
  }
});
</script>

<template>
  <div class="st-page st-converters-page">
    <UiPageLoading v-if="!ready && !loadError" :label="t('converters.loadingConverterData')" />

    <div
      v-else-if="!ready"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("converters.failedLoadConverterDataError", { error: loadError }) }}</p>
      <UiButton @click="loadAll" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("common.reload") }}
      </UiButton>
    </div>

    <template v-else>
      <!-- Connected overview -->
      <div v-if="dockerConnected" class="st-conv-top">
        <section class="st-card st-stats-card" :aria-label="t('converters.managedConverterOverviewMetrics')">
          <div class="st-stats-grid">
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("converters.managedInstances") }}</p>
              <p class="st-stat-value">
                {{ runningInstances }} <span class="st-stat-value__unit">/ {{ instances.length }}</span>
              </p>
              <p class="st-stat-meta">{{ t("converters.runningTotal") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("converters.autoUpdate") }}</p>
              <p class="st-stat-value">
                {{ autoUpdateInstances }} <span class="st-stat-value__unit">/ {{ instances.length }}</span>
              </p>
              <p class="st-stat-meta">{{ t("admin.switchedOn") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("converters.activeTasks") }}</p>
              <p class="st-stat-value">{{ activeTaskList.length }}</p>
              <p class="st-stat-meta">{{ t("converters.installUpdateRollback") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("converters.defaultNetwork") }}</p>
              <p class="st-stat-value st-stat-value--compact" :title="dockerResolvedNetwork">
                {{ dockerResolvedNetwork || t("admin.autoDetect") }}
              </p>
              <p class="st-stat-meta">{{ dockerEndpointSourceLabel }}</p>
            </div>
          </div>
        </section>
        <div class="st-conv-top-actions">
          <UiButton variant="quiet" size="sm" @click="openTaskCenter()">
            <RefreshCw v-if="activeTaskList.length > 0" class="h-3.5 w-3.5 animate-spin" />
            <Activity v-else class="h-3.5 w-3.5" />
            {{ t("converters.taskHistory") }}
            <span v-if="activeTaskList.length > 0" class="st-conv-task-badge">{{ activeTaskList.length }}</span>
          </UiButton>
          <UiButton :disabled="loading" @click="loadAll" variant="quiet" size="sm">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("admin.refresh") }}
          </UiButton>
          <UiButton @click="openInstall()" variant="primary" size="sm">
            <Plus class="h-3.5 w-3.5" />
            {{ t("admin.installConverter") }}
          </UiButton>
        </div>
      </div>

      <!-- Docker connection gate -->
      <section
        v-if="!dockerConnected"
        id="converters-docker-gate"
        class="st-card st-settings-section"
      >
        <header class="st-settings-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--amber"><PlugZap class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <h3>{{ t("converters.connectDocker") }}</h3>
                <el-tag class="st-pill st-pill--dot" :class="dockerGatePillClass">
                  {{ dockerGateLabel }}
                </el-tag>
              </div>
              <p class="st-card-meta">
                {{ t("converters.managedOptional", { name: branding.name }) }}
              </p>
            </div>
          </div>
          <UiButton
            variant="quiet"
            size="sm"
            :disabled="loading || loadingDockerNetworks"
            @click="loadAll"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading || loadingDockerNetworks }" />
            {{ t("admin.recheck") }}
          </UiButton>
        </header>
        <div class="st-settings-section-body space-y-4">
          <div class="st-docker-gate-steps">
            <div class="st-docker-gate-step">
              <span class="st-docker-gate-step-no">1</span>
              <div class="min-w-0 flex-1">
                <p class="st-docker-gate-step-title">{{ t("converters.mountSocket") }}</p>
                <p class="st-docker-gate-step-desc"><span class="mono">/var/run/docker.sock</span></p>
              </div>
            </div>
            <span class="st-docker-gate-arrow" aria-hidden="true"><ArrowRight class="h-3.5 w-3.5" /></span>
            <div class="st-docker-gate-step">
              <span class="st-docker-gate-step-no">2</span>
              <div class="min-w-0 flex-1">
                <p class="st-docker-gate-step-title">{{ t("converters.restartContainer") }}</p>
                <p v-if="detectedDockerApiUrl" class="st-docker-gate-step-desc">
                  {{ t("converters.detected") }} <span class="mono text-ink">{{ detectedDockerApiUrl }}</span>
                </p>
                <p v-else-if="converterSettings?.dockerConfigured" class="st-docker-gate-step-desc">
                  <span class="mono text-ink">{{ converterSettings.dockerApiUrl }}</span>
                </p>
                <p v-else class="st-docker-gate-step-desc">{{ t("converters.autoDetectsDefaultNetwork") }}</p>
              </div>
            </div>
            <span class="st-docker-gate-arrow" aria-hidden="true"><ArrowRight class="h-3.5 w-3.5" /></span>
            <div class="st-docker-gate-step">
              <span class="st-docker-gate-step-no">3</span>
              <div class="min-w-0 flex-1">
                <p class="st-docker-gate-step-title">{{ t("converters.installInstance") }}</p>
                <p class="st-docker-gate-step-desc">{{ t("converters.deployRegisterBackend") }}</p>
              </div>
            </div>
          </div>

          <DockerSocketGuide embedded />

          <div
            v-if="dockerNetworksError && (converterSettings?.dockerConfigured || Boolean(detectedDockerApiUrl))"
            class="st-docker-result st-docker-result--error"
            role="alert"
          >
            <CircleX class="h-4 w-4 shrink-0" />
            <div class="min-w-0">
              <p class="st-docker-result-title">{{ t("converters.dockerConnectionFailed") }}</p>
              <p class="st-docker-result-desc break-words">{{ dockerNetworksError }}</p>
            </div>
          </div>
        </div>
      </section>

      <!-- Instances -->
      <section v-if="dockerConnected" id="converters-instances" class="st-flat-section">
        <header class="st-flat-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <h3 class="st-section-title">{{ t("converters.managedInstances") }}</h3>
                <el-tag class="st-pill">{{ instances.length }}</el-tag>
              </div>
              <p class="st-card-meta">{{ t("converters.syncedBackendPool") }}</p>
            </div>
          </div>
          <UiButton
            :disabled="instances.length === 0 || busyKey !== null || hasActiveTaskAction('auto-update')"
            variant="quiet"
            size="sm"
            @click="runAutoUpdate"
          >
            <Download class="h-3.5 w-3.5" />
            {{ busyKey === "auto-update" ? t("converters.submitting") : t("converters.checkAutoUpdate") }}
          </UiButton>
        </header>

        <div v-if="primaryActiveTask" class="st-conv-active-strip !mt-0">
          <span class="st-conv-active-icon"><RefreshCw class="h-3.5 w-3.5 animate-spin" /></span>
          <div class="min-w-0 flex-1">
            <p class="st-conv-active-title">
              {{ converterTaskActionLabel(primaryActiveTask.action) }} · {{ primaryActiveTask.instanceName }}
              <span class="st-conv-active-stage" :class="converterTaskStatusClass(primaryActiveTask.status)">
                {{ converterTaskStatusLabel(primaryActiveTask.status) }} · {{ primaryActiveTask.stageLabel }}
              </span>
            </p>
            <p class="st-conv-active-desc">
              {{ primaryActiveTask.message }}
              <span v-if="activeTaskList.length > 1"> · {{ t("converters.countMoreTask", { count: activeTaskList.length - 1 }) }}</span>
            </p>
          </div>
          <UiButton variant="quiet" size="sm" @click="openTaskCenter(primaryActiveTask.id)">
            <FileText class="h-3.5 w-3.5" />
            {{ t("converters.viewLogs") }}
          </UiButton>
        </div>

        <div v-if="instances.length > 0" class="st-auto-grid">
          <div v-for="inst in instances" :key="inst.id" class="st-card st-backend-card flex flex-col p-4">
            <div class="flex items-start justify-between gap-3">
              <div class="flex min-w-0 items-center gap-2.5">
                <span class="st-head-icon st-head-icon--teal"><Server class="h-3.5 w-3.5" /></span>
                <div class="min-w-0">
                  <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">{{ inst.name }}</h3>
                  <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="inst.url">{{ inst.url || t("converters.backendUrlNotRegistered") }}</p>
                </div>
              </div>
              <el-tag class="st-pill st-pill--dot shrink-0" :class="statusMeta(inst).className">
                {{ statusMeta(inst).label }}
              </el-tag>
            </div>

            <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
              <el-tag class="st-pill">subconverter</el-tag>
              <el-tag v-if="inst.driver !== 'docker'" class="st-pill st-pill--warn">{{ DRIVER_LABELS[inst.driver] ?? inst.driver }}</el-tag>
              <el-tag v-if="inst.autoUpdate" class="st-pill st-pill--accent">{{ t("converters.autoUpdate") }}</el-tag>
              <el-tag v-if="inst.hasPreviousVersion" class="st-pill">{{ t("converters.rollbackAvailable") }}</el-tag>
            </div>

            <dl class="mt-3 grid grid-cols-2 gap-x-3 gap-y-2 rounded-field border border-line bg-soft px-3 py-2.5 text-[11px] text-ink-3">
              <div class="min-w-0">
                <dt>{{ t("converters.image") }}</dt>
                <dd class="mono mt-0.5 truncate text-ink-2" :title="inst.image">{{ inst.image || "—" }}</dd>
              </div>
              <div class="min-w-0">
                <dt>{{ t("converters.imageDigest") }}</dt>
                <dd class="mono mt-0.5 text-ink-2" :title="inst.currentDigest">{{ shortDigest(inst.currentDigest || inst.imageId) }}</dd>
              </div>
              <div>
                <dt>{{ t("converters.portBackend") }}</dt>
                <dd class="mono mt-0.5 text-ink-2">{{ inst.port }} · {{ inst.backendId ? ("#" + inst.backendId) : t("converters.notRegistered") }}</dd>
              </div>
              <div class="min-w-0">
                <dt>{{ t("converters.lastChecked") }}</dt>
                <dd class="mt-0.5 truncate text-ink-2">{{ inst.lastCheckedAt ? formatTime(inst.lastCheckedAt) : t("admin.notCheckedYet") }}</dd>
              </div>
              <div v-if="inst.driver === 'docker'" class="col-span-2 flex flex-wrap items-center gap-x-2 gap-y-1 border-t border-line pt-2">
                <dt class="inline-flex items-center gap-1">
                  <RefreshCw class="h-3 w-3" aria-hidden="true" />{{ t("docker.restartPolicy") }}
                </dt>
                <dd class="flex flex-wrap items-center gap-x-2 text-ink-2">
                  <span>{{ restartPolicyOption(inst.dockerConfig?.restartPolicy)?.label ?? t("common.unknown") }}</span>
                  <span v-if="inst.containerId && !inst.dockerConfig?.restartPolicy?.trim()" class="text-ink-3">
                    {{ t("docker.restartOnRecreate") }}
                  </span>
                </dd>
              </div>
            </dl>

            <p
              v-if="inst.driver === 'docker' && dockerConfigSummary(inst)"
              class="mt-2 truncate text-[11px] text-ink-3"
              :title="dockerConfigSummary(inst)"
            >
              {{ dockerConfigSummary(inst) }}
            </p>

            <div v-if="activeTaskFor(inst.id)" class="st-conv-card-task">
              <span class="st-conv-card-task-icon" :class="converterTaskStatusClass(activeTaskFor(inst.id)?.status ?? '')">
                <RefreshCw class="h-3 w-3 animate-spin" />
              </span>
              <div class="min-w-0 flex-1">
                <p class="st-conv-card-task-title">
                  {{ converterTaskActionLabel(activeTaskFor(inst.id)?.action ?? "") }}
                  <span>· {{ activeTaskFor(inst.id)?.stageLabel }}</span>
                </p>
                <p class="st-conv-card-task-desc">{{ activeTaskFor(inst.id)?.message }}</p>
              </div>
              <el-button
                link
                type="primary"
                class="st-conv-card-task-link"
                @click="openTaskCenter(activeTaskFor(inst.id)?.id)"
              >
                {{ t("converters.viewLogs") }}
              </el-button>
            </div>

            <p
              v-if="inst.lastError"
              class="mt-2 max-h-24 overflow-y-auto rounded-field bg-danger-soft px-2.5 py-1.5 text-[11px] leading-relaxed whitespace-pre-wrap break-all text-danger"
              :title="inst.lastError"
            >
              {{ inst.lastError }}
            </p>

            <p
              v-if="inst.driver !== 'docker'"
              class="mt-2 rounded-field bg-warn-soft px-2.5 py-1.5 text-[11px] leading-relaxed text-warn"
            >
              {{ t("converters.processDeprecated") }}
            </p>

            <div class="mt-auto pt-3">
              <div
                v-if="inst.driver === 'docker'"
                class="st-conv-schedule flex min-h-[34px] flex-wrap items-center justify-between gap-2 border-t border-line pt-2.5 text-[11.5px] text-ink-3"
              >
                <span class="flex items-center gap-2">
                  <UiSwitch
                    :model-value="inst.autoUpdate"
                    :disabled="isInstanceBusy(inst)"
                    :label="inst.autoUpdate ? t('converters.disableAutoUpdate') : t('converters.enableAutoUpdate')"
                    @update:model-value="toggleAutoUpdate(inst)"
                  />
                  {{ t("converters.autoUpdate") }}
                </span>
                <label v-if="inst.autoUpdate" class="st-interval-field flex items-center gap-1.5 whitespace-nowrap">
                  {{ t("converters.interval") }}
                  <el-input-number
                    :model-value="inst.updateIntervalSec"
                    :aria-label="t('converters.autoUpdateIntervalSeconds')"
                    :min="60"
                    :max="86400"
                    class="st-el-number st-el-number--inline mono"
                    :disabled="isInstanceBusy(inst)"
                    @change="onIntervalChange(inst, $event)"
                  />
                  {{ t("converters.seconds") }}
                </label>
              </div>

              <div class="st-conv-actions mt-3 flex flex-wrap items-center justify-between gap-1.5">
                <div v-if="inst.driver === 'docker'" class="flex shrink-0 items-center gap-1.5">
                  <UiButton
                    v-if="inst.status !== 'running'"
                    :disabled="isInstanceBusy(inst)"
                    variant="soft"
                    size="sm"
                    class="h-8 px-2.5"
                    @click="instanceAction(inst, 'start')"
                  >
                    <Play class="h-3 w-3" />
                    {{ t("converters.start") }}
                  </UiButton>
                  <UiConfirmPopover
                    v-else
                    :width="280"
                    placement="bottom-start"
                    tone="danger"
                    :confirm-label="t('converters.confirmStop')"
                    :text="t('converters.stopNameManagedBackendPauseServing', { name: inst.name })"
                    @confirm="instanceAction(inst, 'stop')"
                  >
                    <template #reference="{ open: confirmOpen }">
                      <UiButton
                        :disabled="isInstanceBusy(inst)"
                        :variant="confirmOpen ? 'danger-quiet' : 'quiet'"
                        size="sm"
                        class="h-8 px-2.5"
                        :aria-expanded="confirmOpen"
                      >
                        <Square class="h-3 w-3" />
                        {{ t("converters.stop") }}
                      </UiButton>
                    </template>
                  </UiConfirmPopover>
                  <UiConfirmPopover
                    v-if="updateReady[inst.id]"
                    :width="288"
                    placement="bottom-start"
                    :confirm-label="t('converters.confirmUpdate')"
                    :text="updateConfirmText(inst)"
                    @confirm="confirmInstanceUpdate(inst)"
                  >
                    <template #reference="{ open: confirmOpen }">
                      <UiButton
                        :disabled="isInstanceBusy(inst)"
                        :variant="confirmOpen ? 'ghost' : 'soft'"
                        size="sm"
                        class="h-8 px-2.5"
                        :title="t('converters.newVersionFoundClickConfirmUpdate')"
                        :aria-label="t('converters.newVersionFoundClickConfirmUpdate')"
                        :aria-expanded="confirmOpen"
                      >
                        <Download class="h-3 w-3" />
                        {{ t("converters.update") }}
                        <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-brand" aria-hidden="true" />
                      </UiButton>
                    </template>
                  </UiConfirmPopover>
                  <UiButton
                    v-else
                    :disabled="isInstanceBusy(inst)"
                    :loading="isCheckingUpdate(inst)"
                    variant="quiet"
                    size="sm"
                    class="h-8 px-2.5"
                    @click="requestInstanceUpdate(inst)"
                  >
                    <Download v-if="!isCheckingUpdate(inst)" class="h-3 w-3" />
                    {{ t("converters.update") }}
                  </UiButton>
                </div>
                <div class="ml-auto flex shrink-0 items-center">
                  <ConverterCardMenu
                    :name="inst.name"
                    :docker="inst.driver === 'docker'"
                    :has-previous-version="inst.hasPreviousVersion"
                    :disabled="isInstanceBusy(inst)"
                    @restart="instanceAction(inst, 'restart')"
                    @rollback="instanceAction(inst, 'rollback')"
                    @logs="viewLogs(inst)"
                    @configure="openConfig(inst)"
                    @uninstall="confirmDeleteInstance(inst)"
                  />
                </div>
              </div>
            </div>
          </div>
        </div>
        <div v-else class="st-card">
          <EmptyState
            :icon="Boxes"
            :title="hasActiveTaskAction('install') ? t('converters.installingConverter') : t('converters.noConverterInstalledYet')"
            :description="
              hasActiveTaskAction('install')
                ? t('converters.checkProgressLogsTaskHistory')
                : t('converters.startsAutomaticallySyncsBackendPool')
            "
          >
            <template #action>
              <UiButton variant="primary" size="sm" @click="openInstall()">
                <Plus class="h-3.5 w-3.5" />
                {{ t("admin.installConverter") }}
              </UiButton>
            </template>
          </EmptyState>
        </div>
      </section>

      <!-- Weight suggestions -->
      <section
        v-if="dockerConnected"
        id="converters-weights"
        class="st-card st-settings-section"
      >
        <header class="st-settings-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--amber"><Activity class="h-3.5 w-3.5" /></span>
            <div class="flex flex-wrap items-center gap-2">
              <h3>{{ t("converters.weightSuggestions") }}</h3>
              <el-tag class="st-pill">{{ t("converters.referenceOnly") }}</el-tag>
            </div>
          </div>
          <UiButton :disabled="loadingWeight" @click="refreshWeight" variant="quiet" size="sm">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingWeight }" />
            {{ t("converters.refreshSuggestions") }}
          </UiButton>
        </header>
        <div class="st-settings-section-body">
          <div v-if="weight && weight.items.length > 0" class="st-auto-grid">
            <div
              v-for="item in weight.items"
              :key="item.backendId"
              class="flex flex-col rounded-card border border-line bg-surface px-3.5 py-3 text-xs"
            >
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="font-medium text-ink">{{ item.name }}</span>
                <el-tag v-if="item.lowSample" class="st-pill st-pill--warn">{{ t("converters.lowSampleSize") }}</el-tag>
                <el-tag v-if="!item.enabled" class="st-pill">{{ t("common.disabled") }}</el-tag>
                <el-tag v-if="item.drain" class="st-pill">{{ t("admin.draining") }}</el-tag>
                <el-tag class="st-pill" :class="item.online ? 'st-pill--ok' : 'st-pill--danger'">
                  {{ item.online ? t("admin.online") : t("admin.offline") }}
                </el-tag>
                <span class="mono ml-auto text-ink-2">
                  {{ item.currentWeight }} → <strong class="text-ink">{{ item.suggestedWeight }}</strong>
                </span>
              </div>
              <p class="mt-1.5 text-[11px] text-ink-3">
                {{ t("converters.requestsRequestsSuccessRateRateLatency", { requests: item.requests, rate: Math.round((item.successRate || 0) * 100), latency: item.ewmaLatencyMs ?? "—" }) }}
              </p>
              <div class="mt-auto flex items-center justify-between gap-2 pt-2">
                <span class="min-w-0 flex-1 text-[11px] leading-relaxed text-ink-3">{{ item.rationale }}</span>
                <UiButton
                  v-if="item.suggestedWeight !== item.currentWeight && item.enabled && !item.drain"
                  :disabled="busyKey !== null"
                  variant="quiet"
                  size="sm"
                  class="h-7 shrink-0 px-2.5"
                  @click="applyWeight(item)"
                >
                  {{ t("common.apply") }}
                </UiButton>
              </div>
            </div>
          </div>
          <EmptyState v-else :icon="Activity" :title="t('converters.noWeightSuggestions')" :description="t('converters.calculatedSuccessRateLatencyOnceSamples')" />
          <p v-if="weight && weight.notes.length > 0" class="st-hint mt-3">
            {{ weight.notes.join(" · ") }}
          </p>
        </div>
      </section>

      <!-- Docker environment -->
      <section
        v-if="dockerConnected"
        id="converters-docker"
        class="st-card st-settings-section"
      >
        <header class="st-settings-section-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--teal">
              <Server class="h-3.5 w-3.5" />
            </span>
            <div class="flex flex-wrap items-center gap-2">
              <h3>{{ t("converters.dockerEnvironment") }}</h3>
              <el-tag class="st-pill st-pill--dot st-pill--ok">
                {{ dockerUsesLocalEndpoint ? t("converters.localConnected") : t("converters.connected") }}
              </el-tag>
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <UiButton variant="ghost" size="sm" @click="mountGuideOpen = !mountGuideOpen">
              <ChevronDown
                class="h-3.5 w-3.5 transition-transform duration-200"
                :class="{ 'rotate-180': mountGuideOpen }"
              />
              {{ t("converters.mountReference") }}
            </UiButton>
            <UiButton :loading="loading" :disabled="loading || loadingDockerNetworks" @click="loadAll" variant="quiet" size="sm">
              <RefreshCw v-if="!loading" class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingDockerNetworks }" />
              {{ t("admin.recheck") }}
            </UiButton>
          </div>
        </header>
        <div class="st-settings-section-body">
          <div class="grid grid-cols-1 gap-3 lg:grid-cols-2">
            <div class="st-settings-block rounded-card border border-line bg-soft px-3.5 py-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="st-label !mb-0">{{ t("converters.endpoint") }}</span>
                <el-tag class="st-pill st-pill--ok">{{ dockerEndpointSourceLabel }}</el-tag>
              </div>
              <code class="mono mt-1.5 block break-all text-[12px] text-ink">{{ converterSettings?.dockerApiUrl || t("converters.dockerSocketNotDetected") }}</code>
            </div>
            <div class="st-settings-block rounded-card border border-line bg-soft px-3.5 py-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="st-label !mb-0">{{ t("converters.defaultNetwork") }}</span>
                <el-tag class="st-pill st-pill--ok">{{ t("admin.autoDetect") }}</el-tag>
              </div>
              <p class="mono mt-1.5 text-[12px] text-ink">{{ dockerResolvedNetwork || t("converters.noNetworksDetected") }}</p>
            </div>
          </div>
          <UiCollapse :open="mountGuideOpen">
            <div class="pt-3">
              <DockerSocketGuide compact />
            </div>
          </UiCollapse>
        </div>
      </section>
    </template>

    <!-- Install dialog -->
    <UiDialog
      :open="installModal.open"
      :title="t('admin.installConverter')"
      :description="t('converters.deploymentHint')"
      size="lg"
      @update:open="(value) => !value && (installModal.open = false)"
    >
      <form id="converter-install-form" class="st-install-form" @submit.prevent="submitInstall">
        <el-alert
          v-if="installModal.error"
          :title="installModal.error"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert"
        />
        <section class="st-form-section st-form-section--blue">
          <header class="st-form-section-head">
            <span class="st-form-section-icon"><Boxes class="h-3.5 w-3.5" /></span>
            <div class="st-form-section-copy">
              <h3 class="st-form-section-title">{{ t("converters.imageStep") }}</h3>
              <p class="st-form-section-desc">{{ t("converters.chooseEngineImagePresetCustomTag") }}</p>
            </div>
          </header>
          <div class="st-form-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("converters.converters") }}</label>
                <UiSelect
                  :model-value="installModal.engine"
                  :options="installEngineOptions"
                  :aria-label="t('converters.converterType')"
                  @update:model-value="onInstallEngineChange"
                />
                <p class="st-hint">{{ selectedInstallEngine.description }}</p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("converters.image") }}</label>
                <UiSelect
                  v-model="installModal.imagePreset"
                  :options="installImageOptions"
                  :aria-label="t('converters.imageVersion')"
                  :class="{ 'st-field-invalid': installModal.imagePreset !== 'custom' && Boolean(installErrors.image) }"
                  :aria-invalid="installModal.imagePreset !== 'custom' && Boolean(installErrors.image)"
                />
                <p v-if="installErrors.image && installModal.imagePreset !== 'custom'" class="st-field-error" role="alert">
                  {{ installErrors.image }}
                </p>
                <p v-else class="st-hint">
                  {{ t("converters.actualImage") }}<span class="mono break-words text-ink-2">{{ installResolvedImage || "—" }}</span>
                </p>
              </div>
            </div>

            <div v-if="installModal.imagePreset === 'custom'">
              <label class="st-label st-label--required">{{ t("converters.customImageTag") }}</label>
              <el-input
                v-model="installModal.customImage"
                :aria-label="t('converters.customImageLabel')"
                :placeholder="t('converters.enterTagImageUrlEG')"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(installErrors.image) }"
                :aria-invalid="Boolean(installErrors.image)"
              />
              <p v-if="installErrors.image" class="st-field-error" role="alert">{{ installErrors.image }}</p>
              <p v-else class="st-hint">
                {{ t("converters.plainTagAutomaticallyExpanded") }} <span class="mono">{{ installImageRepository }}</span>{{ t("converters.onlyFollowingImageRepositoriesAllowed") }}
                <span class="mono">{{ installImageRepositories.join(t("admin.listSeparator")) }}</span>{{ t("converters.imagePrefixesSuch") }}
                <span class="mono">docker.1ms.run/...</span>{{ t("converters.otherImagesRejected") }}
              </p>
            </div>
          </div>
        </section>

        <section class="st-form-section st-form-section--teal">
          <header class="st-form-section-head">
            <span class="st-form-section-icon"><Server class="h-3.5 w-3.5" /></span>
            <div class="st-form-section-copy">
              <h3 class="st-form-section-title">{{ t("converters.instanceStep") }}</h3>
              <p class="st-form-section-desc">{{ t("converters.setInstanceNamePrimaryContainerPort") }}</p>
            </div>
          </header>
          <div class="st-form-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("converters.instanceName") }}</label>
                <el-input
                  v-model="installModal.name"
                  :aria-label="t('converters.instanceName')"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(installErrors.name) }"
                  :aria-invalid="Boolean(installErrors.name)"
                  :placeholder="t('converters.namePlaceholder')"
                />
                <p v-if="installErrors.name" class="st-field-error" role="alert">{{ installErrors.name }}</p>
                <p v-else class="st-hint">{{ t("converters.startsLetterDigitOnlyLettersDigits") }}</p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("admin.containerPort") }}</label>
                <el-input-number
                  v-model="installModal.port"
                  :aria-label="t('admin.containerPort')"
                  :min="1"
                  :max="65535"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(installErrors.port) }"
                  :aria-invalid="Boolean(installErrors.port)"
                />
                <p v-if="installErrors.port" class="st-field-error" role="alert">{{ installErrors.port }}</p>
                <p v-else class="st-hint">{{ t("converters.portListenInsideContainerNotMapped") }}</p>
              </div>
            </div>
          </div>
        </section>

        <ConverterDockerFields
          :form="installDockerForm"
          :networks="dockerNetworks"
          :network-details="dockerNetworkDetails"
          :loading="loadingDockerNetworks"
          :default-network="dockerResolvedNetwork"
          :show-ports="false"
          :numbered="true"
          :errors="installErrors"
          @refresh="loadDockerNetworks"
        />
        <p v-if="dockerNetworksError" class="st-hint !mt-0 text-warn">
          {{ t("converters.failedLoadNetworksErrorCurrentNetwork", { error: dockerNetworksError }) }}
        </p>

        <section class="st-form-section st-form-section--green">
          <header class="st-form-section-head">
            <span class="st-form-section-icon"><Settings2 class="h-3.5 w-3.5" /></span>
            <div class="st-form-section-copy">
              <h3 class="st-form-section-title">{{ t("converters.environmentStep") }}</h3>
              <p class="st-form-section-desc">{{ t("converters.optionalEnvVarsImageAutoUpdate") }}</p>
            </div>
          </header>
          <div class="st-form-section-body">
            <div>
              <label class="st-label">{{ t("converters.environmentVariables") }}</label>
              <UiTextarea
                v-model="installModal.envText"
                :placeholder="t('converters.environmentPlaceholder')"
                :aria-label="t('converters.environmentVariables')"
                :class="{ 'st-field-invalid': Boolean(installErrors.envText) }"
                :aria-invalid="Boolean(installErrors.envText)"
              />
              <p v-if="installErrors.envText" class="st-field-error" role="alert">{{ installErrors.envText }}</p>
              <p v-else class="st-hint">{{ t("converters.onePerLineNameValueFormat") }}</p>
            </div>
            <div class="st-install-auto-update">
              <label class="flex items-center gap-2.5 text-xs text-ink">
                <UiSwitch v-model="installModal.autoUpdate" :label="t('converters.enableAutoUpdate')" />
                {{ t("converters.autoUpdate") }}
              </label>
              <label v-if="installModal.autoUpdate" class="flex items-center gap-2 text-xs text-ink-2">
                <span class="st-label st-label--required !mb-0">{{ t("converters.checkInterval") }}</span>
                <el-input-number
                  v-model="installModal.updateIntervalSec"
                  :aria-label="t('converters.autoUpdateIntervalSeconds')"
                  :min="60"
                  :max="86400"
                  class="st-el-number !w-[100px] mono"
                  :class="{ 'st-field-invalid': Boolean(installErrors.updateIntervalSec) }"
                  :aria-invalid="Boolean(installErrors.updateIntervalSec)"
                />
                {{ t("converters.seconds") }}
              </label>
            </div>
            <p v-if="installErrors.updateIntervalSec" class="st-field-error" role="alert">
              {{ installErrors.updateIntervalSec }}
            </p>
            <p class="st-hint !mt-0">
              {{ t("converters.versionHint") }}
            </p>
          </div>
        </section>

      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="installModal.submitting" @click="installModal.open = false">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton type="submit" form="converter-install-form" variant="primary" size="sm" :loading="installModal.submitting">
          <Download v-if="!installModal.submitting" class="h-3.5 w-3.5" />
          {{ installModal.submitting ? t("converters.submittingInstallTask") : t("converters.installStart") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Container config dialog -->
    <UiDialog
      :open="configModal.open"
      :title="t('converters.containerConfigurationName', { name: configModal.name })"
      :description="configHint"
      size="lg"
      @update:open="(value) => !value && (configModal.open = false)"
    >
      <form id="converter-config-form" class="space-y-4" @submit.prevent="submitConfig">
        <el-alert
          v-if="configModal.error"
          :title="configModal.error"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert"
        />
        <ConverterDockerFields
          :form="configDockerForm"
          :networks="dockerNetworks"
          :network-details="dockerNetworkDetails"
          :loading="loadingDockerNetworks"
          :default-network="dockerResolvedNetwork"
          :errors="configErrors"
          @refresh="loadDockerNetworks"
        />
        <p v-if="dockerNetworksError" class="st-hint !mt-0 text-warn">
          {{ t("converters.networkDetectionFailed", { error: dockerNetworksError }) }}
        </p>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="configModal.submitting" @click="configModal.open = false">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton type="submit" form="converter-config-form" variant="primary" size="sm" :loading="configModal.submitting">
          <Save v-if="!configModal.submitting" class="h-3.5 w-3.5" />
          {{ configModal.submitting ? t("admin.saving") : t("admin.saveConfiguration") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConverterTaskCenter
      :open="taskCenter.open"
      :tasks="taskCenter.tasks"
      :active-count="taskCenter.activeCount"
      :selected-id="taskCenter.selectedId"
      :detail="taskCenter.detail"
      :detail-loading="taskCenter.detailLoading"
      @update:open="onTaskCenterOpenChange"
      @select="selectTask"
      @refresh="refreshTaskCenter(true)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <!-- Container logs dialog -->
    <UiDialog
      :open="logsDialog.open"
      :title="logsDialog.title"
      :description="t('converters.last300LinesStdoutStderr')"
      size="xl"
      @update:open="(value) => !value && (logsDialog.open = false)"
    >
      <template #icon>
        <span class="st-head-icon st-head-icon--teal" aria-hidden="true">
          <Terminal class="h-4 w-4" />
        </span>
      </template>
      <div v-if="logsDialog.loading" class="flex items-center gap-2 py-6 text-xs text-ink-3">
        <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
        {{ t("converters.loadingLogs") }}
      </div>
      <div
        v-else-if="logsDialog.error"
        class="rounded-field border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger"
        role="alert"
      >
        {{ logsDialog.error }}
      </div>
      <LogCodeViewer
        v-else
        :lines="containerLogLines"
        :title="t('converters.containerLogs')"
        :empty-text="t('converters.noLogOutput')"
        height-mode="capped"
        max-height="min(56dvh, 500px)"
        :show-level="false"
        :show-auto-scroll="false"
        :live="false"
        :auto-scroll="false"
        :copied="isCopied(LOGS_COPY_KEY)"
        :active-key="logsDialog.instanceId"
        :open="logsDialog.open"
        @copy="copyLogs"
      />
      <template #footer>
        <UiButton :loading="logsDialog.loading" variant="quiet" size="sm" @click="refreshLogs">
          <RefreshCw v-if="!logsDialog.loading" class="h-3.5 w-3.5" />
          {{ t("admin.refresh") }}
        </UiButton>
        <UiButton variant="quiet" size="sm" @click="logsDialog.open = false">{{ t("common.close") }}</UiButton>
      </template>
    </UiDialog>

  </div>
</template>
