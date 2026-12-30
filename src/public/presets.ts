import { TARGET_OPTIONS, createDefaultForm, type ConverterForm } from "./converter";

export const PUBLIC_PRESETS_STORAGE_KEY = "subgate.public.presets.v1";
export const PUBLIC_PRESETS_SCHEMA_VERSION = 1;
export const MAX_LOCAL_PRESETS = 8;
export const MAX_RECENT_RECORDS = 5;

const VALID_TARGET_KEYS = new Set(TARGET_OPTIONS.map((item) => item.key));

/** Non-sensitive converter form fields only — sourceSubUrl is intentionally excluded. */
export interface PublicPresetOptions {
  targetKey: string;
  remoteConfig: string;
  skipDefaultRule?: boolean;
  includeRemarks: string;
  excludeRemarks: string;
  filename: string;
  rename: string;
  devid: string;
  interval: string;
  emoji: boolean;
  insert: boolean;
  nodeList: boolean;
  udp: boolean;
  xudp: boolean;
  tfo: boolean;
  sort: boolean;
  expand: boolean;
  scv: boolean;
  fdn: boolean;
  appendType: boolean;
  tls13: boolean;
  newName: boolean;
  surgeDoh: boolean;
  clashDoh: boolean;
  singboxIpv6: boolean;
}

export interface PublicLocalPreset {
  id: string;
  name: string;
  updatedAt: number;
  options: PublicPresetOptions;
}

/** Recent generation history — stores short links only, never raw subscription URLs. */
export interface PublicRecentRecord {
  id: string;
  createdAt: number;
  targetKey: string;
  shortUrl: string;
  nodeCount: number | null;
}

export interface PublicLocalStore {
  version: number;
  presets: PublicLocalPreset[];
  recent: PublicRecentRecord[];
}

function emptyStore(): PublicLocalStore {
  return {
    version: PUBLIC_PRESETS_SCHEMA_VERSION,
    presets: [],
    recent: [],
  };
}

function clampString(value: unknown, maxLen: number): string {
  if (typeof value !== "string") return "";
  return value.trim().slice(0, maxLen);
}

function coerceBool(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}

function isSafeShortUrl(raw: unknown): raw is string {
  if (typeof raw !== "string") return false;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 512) return false;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
    if (!parsed.pathname.startsWith("/d/") || parsed.pathname.length <= 3) return false;
    if (parsed.search || parsed.hash) return false;
    return true;
  } catch {
    return false;
  }
}

function sanitizePresetOptions(raw: unknown): PublicPresetOptions | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const defaults = createDefaultForm();
  const targetKey =
    typeof obj.targetKey === "string" && VALID_TARGET_KEYS.has(obj.targetKey)
      ? obj.targetKey
      : defaults.targetKey;
  const intervalRaw = clampString(obj.interval, 8);
  const interval =
    intervalRaw && /^[1-9]\d*$/.test(intervalRaw) && Number(intervalRaw) <= 3650
      ? intervalRaw
      : "";

  return {
    targetKey,
    remoteConfig: clampString(obj.remoteConfig, 2048),
    skipDefaultRule: obj.skipDefaultRule === true,
    includeRemarks: clampString(obj.includeRemarks, 512),
    excludeRemarks: clampString(obj.excludeRemarks, 512),
    filename: clampString(obj.filename, 128),
    rename: clampString(obj.rename, 512),
    devid: clampString(obj.devid, 128),
    interval,
    emoji: coerceBool(obj.emoji, defaults.emoji),
    insert: coerceBool(obj.insert, defaults.insert),
    nodeList: coerceBool(obj.nodeList, defaults.nodeList),
    udp: coerceBool(obj.udp, defaults.udp),
    xudp: coerceBool(obj.xudp, defaults.xudp),
    tfo: coerceBool(obj.tfo, defaults.tfo),
    sort: coerceBool(obj.sort, defaults.sort),
    expand: coerceBool(obj.expand, defaults.expand),
    scv: coerceBool(obj.scv, defaults.scv),
    fdn: coerceBool(obj.fdn, defaults.fdn),
    appendType: coerceBool(obj.appendType, defaults.appendType),
    tls13: coerceBool(obj.tls13, defaults.tls13),
    newName: coerceBool(obj.newName, defaults.newName),
    surgeDoh: coerceBool(obj.surgeDoh, defaults.surgeDoh),
    clashDoh: coerceBool(obj.clashDoh, defaults.clashDoh),
    singboxIpv6: coerceBool(obj.singboxIpv6, defaults.singboxIpv6),
  };
}

function sanitizePreset(raw: unknown): PublicLocalPreset | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const id = clampString(obj.id, 64);
  const name = clampString(obj.name, 48);
  const updatedAt =
    typeof obj.updatedAt === "number" && Number.isFinite(obj.updatedAt) && obj.updatedAt > 0
      ? Math.floor(obj.updatedAt)
      : Date.now();
  const options = sanitizePresetOptions(obj.options);
  if (!id || !name || !options) return null;
  return { id, name, updatedAt, options };
}

function sanitizeRecent(raw: unknown): PublicRecentRecord | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const id = clampString(obj.id, 64);
  const createdAt =
    typeof obj.createdAt === "number" && Number.isFinite(obj.createdAt) && obj.createdAt > 0
      ? Math.floor(obj.createdAt)
      : Date.now();
  const targetKey =
    typeof obj.targetKey === "string" && VALID_TARGET_KEYS.has(obj.targetKey)
      ? obj.targetKey
      : "auto";
  if (!id || !isSafeShortUrl(obj.shortUrl)) return null;
  const nodeCount =
    typeof obj.nodeCount === "number" &&
    Number.isInteger(obj.nodeCount) &&
    obj.nodeCount >= 0 &&
    obj.nodeCount <= 1_000_000
      ? obj.nodeCount
      : null;
  return {
    id,
    createdAt,
    targetKey,
    shortUrl: obj.shortUrl.trim(),
    nodeCount,
  };
}

export function extractPresetOptions(form: ConverterForm): PublicPresetOptions {
  return {
    targetKey: VALID_TARGET_KEYS.has(form.targetKey) ? form.targetKey : "auto",
    remoteConfig: clampString(form.remoteConfig, 2048),
    skipDefaultRule: form.skipDefaultRule,
    includeRemarks: clampString(form.includeRemarks, 512),
    excludeRemarks: clampString(form.excludeRemarks, 512),
    filename: clampString(form.filename, 128),
    rename: clampString(form.rename, 512),
    devid: clampString(form.devid, 128),
    interval: clampString(form.interval, 8),
    emoji: Boolean(form.emoji),
    insert: Boolean(form.insert),
    nodeList: Boolean(form.nodeList),
    udp: Boolean(form.udp),
    xudp: Boolean(form.xudp),
    tfo: Boolean(form.tfo),
    sort: Boolean(form.sort),
    expand: Boolean(form.expand),
    scv: Boolean(form.scv),
    fdn: Boolean(form.fdn),
    appendType: Boolean(form.appendType),
    tls13: Boolean(form.tls13),
    newName: Boolean(form.newName),
    surgeDoh: Boolean(form.surgeDoh),
    clashDoh: Boolean(form.clashDoh),
    singboxIpv6: Boolean(form.singboxIpv6),
  };
}

/** Apply non-sensitive preset fields while preserving form.sourceSubUrl untouched. */
export function applyPresetOptionsToForm(form: ConverterForm, options: PublicPresetOptions): void {
  form.targetKey = VALID_TARGET_KEYS.has(options.targetKey) ? options.targetKey : "auto";
  form.remoteConfig = options.remoteConfig;
  form.skipDefaultRule = options.skipDefaultRule === true;
  form.includeRemarks = options.includeRemarks;
  form.excludeRemarks = options.excludeRemarks;
  form.filename = options.filename;
  form.rename = options.rename;
  form.devid = options.devid;
  form.interval = options.interval;
  form.emoji = options.emoji;
  form.insert = options.insert;
  form.nodeList = options.nodeList;
  form.udp = options.udp;
  form.xudp = options.xudp;
  form.tfo = options.tfo;
  form.sort = options.sort;
  form.expand = options.expand;
  form.scv = options.scv;
  form.fdn = options.fdn;
  form.appendType = options.appendType;
  form.tls13 = options.tls13;
  form.newName = options.newName;
  form.surgeDoh = options.surgeDoh;
  form.clashDoh = options.clashDoh;
  form.singboxIpv6 = options.singboxIpv6;
}

export function loadPublicLocalStore(): PublicLocalStore {
  if (typeof window === "undefined") return emptyStore();
  try {
    const raw = window.localStorage.getItem(PUBLIC_PRESETS_STORAGE_KEY);
    if (!raw) return emptyStore();
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return emptyStore();
    }
    const record = parsed as Record<string, unknown>;
    if (record.version !== PUBLIC_PRESETS_SCHEMA_VERSION) {
      return emptyStore();
    }
    const seenPresetIds = new Set<string>();
    const presets: PublicLocalPreset[] = [];
    if (Array.isArray(record.presets)) {
      for (const item of record.presets) {
        const clean = sanitizePreset(item);
        if (!clean || seenPresetIds.has(clean.id)) continue;
        seenPresetIds.add(clean.id);
        presets.push(clean);
        if (presets.length >= MAX_LOCAL_PRESETS) break;
      }
    }
    const seenShortUrls = new Set<string>();
    const recent: PublicRecentRecord[] = [];
    if (Array.isArray(record.recent)) {
      for (const item of record.recent) {
        const clean = sanitizeRecent(item);
        if (!clean || seenShortUrls.has(clean.shortUrl)) continue;
        seenShortUrls.add(clean.shortUrl);
        recent.push(clean);
        if (recent.length >= MAX_RECENT_RECORDS) break;
      }
    }
    return {
      version: PUBLIC_PRESETS_SCHEMA_VERSION,
      presets,
      recent,
    };
  } catch {
    return emptyStore();
  }
}

export function savePublicLocalStore(store: PublicLocalStore): boolean {
  if (typeof window === "undefined") return false;
  try {
    const payload: PublicLocalStore = {
      version: PUBLIC_PRESETS_SCHEMA_VERSION,
      presets: store.presets.slice(0, MAX_LOCAL_PRESETS),
      recent: store.recent.slice(0, MAX_RECENT_RECORDS),
    };
    window.localStorage.setItem(PUBLIC_PRESETS_STORAGE_KEY, JSON.stringify(payload));
    return true;
  } catch {
    return false;
  }
}

function makeLocalId(prefix: string): string {
  return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
}

export function upsertLocalPreset(
  presets: PublicLocalPreset[],
  name: string,
  form: ConverterForm,
): { next: PublicLocalPreset[]; replaced: boolean; limitReached: boolean } {
  const cleanName = clampString(name, 48);
  if (!cleanName) {
    return { next: presets, replaced: false, limitReached: false };
  }
  const existingIndex = presets.findIndex(
    (item) => item.name.toLowerCase() === cleanName.toLowerCase(),
  );
  const options = extractPresetOptions(form);
  const now = Date.now();

  if (existingIndex >= 0) {
    const updated: PublicLocalPreset = {
      id: presets[existingIndex]!.id,
      name: cleanName,
      updatedAt: now,
      options,
    };
    const next = [updated, ...presets.filter((_, idx) => idx !== existingIndex)];
    return { next: next.slice(0, MAX_LOCAL_PRESETS), replaced: true, limitReached: false };
  }

  if (presets.length >= MAX_LOCAL_PRESETS) {
    return { next: presets, replaced: false, limitReached: true };
  }

  const created: PublicLocalPreset = {
    id: makeLocalId("preset"),
    name: cleanName,
    updatedAt: now,
    options,
  };
  return { next: [created, ...presets], replaced: false, limitReached: false };
}

export function recordRecentShortLink(
  recent: PublicRecentRecord[],
  input: { targetKey: string; shortUrl: string; nodeCount: number | null },
): PublicRecentRecord[] {
  if (!isSafeShortUrl(input.shortUrl)) return recent;
  const cleanUrl = input.shortUrl.trim();
  const targetKey = VALID_TARGET_KEYS.has(input.targetKey) ? input.targetKey : "auto";
  const nodeCount =
    typeof input.nodeCount === "number" &&
    Number.isInteger(input.nodeCount) &&
    input.nodeCount >= 0
      ? input.nodeCount
      : null;

  const entry: PublicRecentRecord = {
    id: makeLocalId("rec"),
    createdAt: Date.now(),
    targetKey,
    shortUrl: cleanUrl,
    nodeCount,
  };
  const deduped = recent.filter((item) => item.shortUrl !== cleanUrl);
  return [entry, ...deduped].slice(0, MAX_RECENT_RECORDS);
}
