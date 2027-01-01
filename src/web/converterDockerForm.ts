import { t } from "@shared/i18n";
import type {
  CatalogEngine,
  DockerContainerConfig,
  DockerMountConfig,
  DockerPortMappingConfig,
} from "@shared/types";

export interface DockerPortFormRow {
  hostIp: string;
  hostPort: string;
  containerPort: string;
  protocol: string;
}

export interface DockerFormState {
  network: string;
  ipAddress: string;
  restartPolicy: string;
  mounts: DockerMountConfig[];
  ports: DockerPortFormRow[];
  dnsText: string;
  extraHostsText: string;
}

export type DockerFormErrors = Record<string, string>;

export interface DockerFormValidation {
  config: DockerContainerConfig | null;
  errors: DockerFormErrors;
}

export interface EnvParseResult {
  env: Record<string, string>;
  error: string | null;
}

const DEFAULT_RESTART_POLICY = "unless-stopped";

export const restartPolicies = [
  {
    value: DEFAULT_RESTART_POLICY,
    get label() { return t("docker.restartUnlessStopped"); },
    get hint() { return t("docker.restartUnlessStoppedHint"); },
  },
  {
    value: "on-failure",
    get label() { return t("docker.restartOnFailure"); },
    get hint() { return t("docker.restartOnFailureHint"); },
  },
  {
    value: "always",
    get label() { return t("docker.restartAlways"); },
    get hint() { return t("docker.restartAlwaysHint"); },
  },
  {
    value: "no",
    get label() { return t("docker.restartNever"); },
    get hint() { return t("docker.restartNeverHint"); },
  },
];

function restartPolicyValue(raw?: string): string {
  return raw?.trim().toLowerCase() || DEFAULT_RESTART_POLICY;
}

export function restartPolicyOption(raw?: string) {
  const value = restartPolicyValue(raw);
  return restartPolicies.find((policy) => policy.value === value);
}

export function emptyDockerForm(): DockerFormState {
  return dockerFormFromConfig();
}

export function dockerFormFromConfig(cfg?: Partial<DockerContainerConfig> | null): DockerFormState {
  return {
    network: cfg?.network ?? "",
    ipAddress: cfg?.ipAddress ?? "",
    restartPolicy: restartPolicyValue(cfg?.restartPolicy),
    mounts: (cfg?.mounts ?? []).map((mount) => ({
      source: mount.source,
      target: mount.target,
      readOnly: !!mount.readOnly,
    })),
    ports: (cfg?.ports ?? []).map((port) => ({
      hostIp: port.hostIp ?? "",
      hostPort: port.hostPort != null ? String(port.hostPort) : "",
      containerPort: port.containerPort ? String(port.containerPort) : "",
      protocol: port.protocol || "",
    })),
    dnsText: (cfg?.dns ?? []).join("\n"),
    extraHostsText: (cfg?.extraHosts ?? []).map((host) => `${host.host}=${host.ip}`).join("\n"),
  };
}

export function isIpv4Address(raw: string): boolean {
  return ipv4ToNumber(raw.trim()) !== null;
}

export function isIpAddress(raw: string): boolean {
  return isIpv4Address(raw) || isIpv6Address(raw);
}

export function isIpv6Address(raw: string): boolean {
  const value = raw.trim();
  if (!value || value.includes("%") || value.includes("/")) return false;
  const halves = value.split("::");
  if (halves.length > 2) return false;
  const left = halves[0] ? halves[0].split(":") : [];
  const right = halves.length === 2 && halves[1] ? halves[1].split(":") : [];
  const groups = [...left, ...right];
  if (groups.some((part) => part === "")) return false;
  let count = 0;
  for (let index = 0; index < groups.length; index++) {
    const part = groups[index]!;
    if (part.includes(".")) {
      if (index !== groups.length - 1 || !isIpv4Address(part)) return false;
      count += 2;
    } else if (/^[0-9a-fA-F]{1,4}$/.test(part)) {
      count += 1;
    } else {
      return false;
    }
  }
  return halves.length === 2 ? count < 8 : count === 8;
}

function ipv4ToNumber(raw: string): number | null {
  const parts = raw.trim().split(".");
  if (parts.length !== 4) return null;
  const octets = parts.map((part) => Number(part));
  if (octets.some((value) => !Number.isInteger(value) || value < 0 || value > 255)) return null;
  if (parts.some((part) => !/^\d{1,3}$/.test(part))) return null;
  const [a, b, c, d] = octets as [number, number, number, number];
  return (((a << 24) >>> 0) + (b << 16) + (c << 8) + d) >>> 0;
}

const DEFAULT_IMAGE_REPOSITORIES = ["asdlokj1qpi23/subconverter"] as const;

export function engineImageRepositories(engine: CatalogEngine | null | undefined): string[] {
  const repositories: string[] = [];
  const add = (value: string | undefined) => {
    const repository = value?.trim();
    if (repository && !repositories.includes(repository)) repositories.push(repository);
  };
  for (const repository of engine?.imageRepositories ?? []) add(repository);
  add(engine?.imageRepository);
  if (repositories.length === 0) repositories.push(...DEFAULT_IMAGE_REPOSITORIES);
  return repositories;
}

export function engineImageRepository(engine: CatalogEngine | null | undefined): string {
  return engineImageRepositories(engine)[0] || "asdlokj1qpi23/subconverter";
}

export function resolveEngineImage(
  engine: CatalogEngine | null | undefined,
  presetId: string,
  customInput: string,
): string {
  const repository = engineImageRepository(engine);
  if (presetId === "custom") {
    const raw = customInput.trim();
    if (!raw) return "";
    return raw.includes("/") ? raw : `${repository}:${raw}`;
  }
  const preset = engine?.images?.find((item) => item.id === presetId) ?? engine?.images?.[0];
  return preset?.image || engine?.image || `${repository}:latest`;
}

export function imageMatchesEngine(engine: CatalogEngine | null | undefined, image: string): boolean {
  const repositories = engineImageRepositories(engine);
  const value = image.trim();
  if (!value) return false;
  const withoutDigest = value.split("@")[0] ?? value;
  const lastSlash = withoutDigest.lastIndexOf("/");
  const lastColon = withoutDigest.lastIndexOf(":");
  const path = lastColon > lastSlash ? withoutDigest.slice(0, lastColon) : withoutDigest;
  return repositories.some(
    (repository) => path === repository || path.endsWith(`/${repository}`),
  );
}

function hasControlOrColon(value: string): boolean {
  return /[\u0000-\u001f\u007f-\u009f:]/.test(value);
}

export function validateDockerForm(form: DockerFormState): DockerFormValidation {
  const errors: DockerFormErrors = {};
  const addError = (key: string, message: string) => {
    if (!errors[key]) errors[key] = message;
  };

  const network = form.network.trim();
  if (network.length > 80 || (network && !/^[A-Za-z0-9_.-]+$/.test(network))) {
    addError("network", t("docker.invalidDockerNetworkName"));
  } else if (network === "host" || network === "none") {
    addError("network", t("docker.dockerNetworkSupportsNoHostNone"));
  }

  const ipAddress = form.ipAddress.trim();
  if (ipAddress && !isIpv4Address(ipAddress)) {
    addError("ipAddress", t("docker.containerIpMustValidIpv4Address"));
  }

  const restartPolicy = restartPolicyOption(form.restartPolicy)?.value;
  if (!restartPolicy) {
    addError("restartPolicy", t("docker.invalidRestartPolicy"));
  }

  const mounts: DockerMountConfig[] = [];
  if (form.mounts.length > 16) {
    addError("mounts", t("docker.mountsCannotExceed16"));
  }
  const mountTargets = new Map<string, number>();
  form.mounts.forEach((row, index) => {
    const source = row.source.trim();
    const target = row.target.trim();
    if (!source && !target) return;
    if (!source) {
      addError(`mount.${index}.source`, t("docker.enterHostPathVolumeName"));
    } else if (source.length > 512 || hasControlOrColon(source)) {
      addError(`mount.${index}.source`, t("docker.invalidHostPathVolumeNameMax"));
    }
    if (!target) {
      addError(`mount.${index}.target`, t("docker.enterContainerPath"));
    } else if (target.length > 512 || target === "/" || !target.startsWith("/") || hasControlOrColon(target)) {
      addError(`mount.${index}.target`, t("docker.containerPathMustAbsolutePathStarting"));
    } else {
      const previous = mountTargets.get(target);
      if (previous !== undefined) {
        addError(`mount.${index}.target`, t("docker.duplicatesContainerPathMountIndex", { index: previous + 1 }));
      } else {
        mountTargets.set(target, index);
      }
    }
    mounts.push({ source, target, readOnly: !!row.readOnly });
  });

  const ports: DockerPortMappingConfig[] = [];
  if (form.ports.length > 32) {
    addError("ports", t("docker.portMappingsCannotExceed32"));
  }
  form.ports.forEach((row, index) => {
    const containerRaw = row.containerPort.trim();
    const hostRaw = row.hostPort.trim();
    const hostIp = row.hostIp.trim();
    const protocol = row.protocol.trim().toLowerCase();
    if (!containerRaw && !hostRaw && !hostIp) return;
    const prefix = `port.${index}`;
    const containerPort = Number(containerRaw);
    if (!containerRaw || !Number.isInteger(containerPort) || containerPort < 1 || containerPort > 65535) {
      addError(`${prefix}.containerPort`, t("admin.containerPortMustInteger165535"));
    }
    if (hostIp && !isIpAddress(hostIp)) {
      addError(`${prefix}.hostIp`, t("docker.invalidHostIpIpv4Ipv6Supported"));
    }
    if (protocol && protocol !== "tcp" && protocol !== "udp") {
      addError(`${prefix}.protocol`, t("docker.protocolSupportsOnlyTcpUdp"));
    }
    let hostPort: number | null = null;
    if (hostRaw) {
      const parsed = Number(hostRaw);
      if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) {
        addError(`${prefix}.hostPort`, t("docker.hostPortMustInteger165535"));
      } else {
        hostPort = parsed;
      }
    } else if (hostIp) {
      addError(`${prefix}.hostPort`, t("docker.hostPortRequiredHostIpProvided"));
    }
    ports.push({ hostIp, hostPort, containerPort, protocol });
  });

  const dns: string[] = [];
  for (const item of form.dnsText.split(/[\s,，]+/).map((value) => value.trim()).filter(Boolean)) {
    if (!isIpAddress(item)) {
      addError("dns", t("docker.invalidDnsAddressItem", { item }));
      break;
    }
    if (!dns.includes(item)) dns.push(item);
  }
  if (!errors.dns && dns.length > 8) {
    addError("dns", t("docker.dnsServersCannotExceed8Currently", { count: dns.length }));
  }

  const extraHosts: DockerContainerConfig["extraHosts"] = [];
  const lines = form.extraHostsText.split(/\r?\n/);
  for (let index = 0; index < lines.length; index++) {
    const line = (lines[index] ?? "").trim();
    if (!line || line.startsWith("#")) continue;
    if (extraHosts.length >= 16) {
      addError("extraHosts", t("docker.extraHostsCannotExceed16"));
      break;
    }
    const separator = line.indexOf("=");
    if (separator <= 0 || separator === line.length - 1) {
      addError("extraHosts", t("docker.lineLineExpectedFormatHostIp", { line: index + 1 }));
      break;
    }
    const host = line.slice(0, separator).trim();
    const ip = line.slice(separator + 1).trim();
    if (!host || host.length > 253 || !/^[A-Za-z0-9._-]+$/.test(host)) {
      addError("extraHosts", t("docker.lineLineInvalidHostname", { line: index + 1 }));
      break;
    }
    if (ip.toLowerCase() !== "host-gateway" && !isIpAddress(ip)) {
      addError("extraHosts", t("docker.lineLineInvalidIpUseIp", { line: index + 1 }));
      break;
    }
    extraHosts.push({ host, ip });
  }

  if (!restartPolicy || Object.keys(errors).length > 0) {
    return { config: null, errors };
  }
  return {
    config: { network, ipAddress, mounts, ports, dns, extraHosts, restartPolicy },
    errors,
  };
}

export function dockerFormToConfig(form: DockerFormState): DockerContainerConfig {
  const result = validateDockerForm(form);
  if (!result.config) {
    throw new Error(Object.values(result.errors)[0] ?? t("docker.invalidDockerConfiguration"));
  }
  return result.config;
}

export function parseEnvTextChecked(raw: string): EnvParseResult {
  const env: Record<string, string> = {};
  const lines = raw.split(/\r?\n/);
  for (let index = 0; index < lines.length; index++) {
    const line = (lines[index] ?? "").trim();
    if (!line || line.startsWith("#")) continue;
    const separator = line.indexOf("=");
    if (separator <= 0) {
      return { env, error: t("docker.lineLineExpectedFormatNameValue", { line: index + 1 }) };
    }
    const key = line.slice(0, separator).trim();
    const value = line.slice(separator + 1).trim();
    if (!key || key.length > 64 || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) {
      return {
        env,
        error: t("docker.lineLineInvalidEnvironmentVariableName", { line: index + 1 }),
      };
    }
    if (value.length > 1024) {
      return { env, error: t("docker.lineLineEnvironmentVariableValueToo", { line: index + 1 }) };
    }
    if (Object.prototype.hasOwnProperty.call(env, key)) {
      return { env, error: t("docker.lineLineDuplicateEnvironmentVariableName", { line: index + 1, key }) };
    }
    if (Object.keys(env).length >= 32) {
      return { env, error: t("docker.environmentVariablesCannotExceed32") };
    }
    env[key] = value;
  }
  return { env, error: null };
}
