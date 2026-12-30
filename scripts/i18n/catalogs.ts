import fs from "node:fs";
import path from "node:path";
import * as shared from "../../src/shared/i18n/zh";
import * as web from "../../src/web/i18n/zh";
import * as publicPage from "../../src/public/i18n/zh";
import * as sharedEn from "../../src/shared/i18n/en";
import * as webEn from "../../src/web/i18n/en";
import * as publicEn from "../../src/public/i18n/en";
import { root, problems, HAN } from "./context";
import type { KeyUse } from "./scan";

const PLACEHOLDER = /\{([A-Za-z0-9_]+)\}/g;
type Catalog = Record<string, Record<string, string>>;
const apps: Record<KeyUse["app"], [Catalog, Catalog]> = {
  shared: [shared, sharedEn], web: [web, webEn], public: [publicPage, publicEn],
};

function validatePair(key: string, zh: string, en: string) {
  if (!zh?.trim() || !en?.trim()) {
    problems.push(`missing or empty translation: ${key}`);
    return;
  }
  if (HAN.test(en)) problems.push(`Chinese in English translation: ${key}`);
  const vars = (text: string) => [...new Set(text.match(PLACEHOLDER))].sort().join(",");
  const forms = zh.includes("{count}") ? en.split("|") : [en];
  if (forms.length > 2 || forms.some(form => !form.trim() || vars(form) !== vars(zh))) {
    problems.push(`plural or placeholder mismatch: ${key}`);
  }
}

export function checkCatalogs(uses: KeyUse[]) {
  const used = new Set(uses.map(use => use.key));
  const missing = new Set<string>();
  const owners = new Map<string, string>();
  const translations = new Map<string, string>();
  for (const [app, [zh, en]] of Object.entries(apps)) {
    const domains = new Set([...Object.keys(zh), ...Object.keys(en)]);
    for (const domain of domains) {
      if (app !== "shared" && Object.hasOwn(shared, domain)) {
        if (zh[domain] !== apps.shared[0][domain] || en[domain] !== apps.shared[1][domain]) {
          problems.push(`${app} shadows shared namespace ${domain}`);
        }
        continue;
      }
      if (owners.has(domain)) problems.push(`duplicate namespace ${domain}`);
      owners.set(domain, app);
      const source = zh[domain] ?? {}, target = en[domain] ?? {};
      for (const id of new Set([...Object.keys(source), ...Object.keys(target)])) {
        const key = `${domain}.${id}`;
        if (!/^[a-z][a-zA-Z0-9]*\.[a-z][a-zA-Z0-9]*$/.test(key)) problems.push(`invalid message key: ${key}`);
        validatePair(key, source[id], target[id]);
        if (!used.has(key)) problems.push(`unused message: ${key}`);
        const pair = JSON.stringify([source[id], target[id]]);
        const existing = translations.get(pair);
        if (existing) problems.push(`duplicate messages: ${existing} and ${key}`);
        translations.set(pair, key);
      }
    }
    for (const lang of ["zh", "en"]) {
      const dir = path.join(root, "src", app, "i18n", lang);
      for (const name of fs.readdirSync(dir)) {
        if (name.endsWith(".json") && owners.get(name.slice(0, -5)) !== app) problems.push(`unregistered catalog: ${dir}/${name}`);
      }
    }
  }
  for (const { key, fields, file, line, app } of uses) {
    const [domain, id, extra] = key.split(".");
    if (extra !== undefined || !apps[app].every(catalog => Object.hasOwn(catalog[domain] ?? {}, id))) {
      missing.add(key);
      problems.push(`${file}:${line} missing ${app} translation for ${key}`);
      continue;
    }
    if (fields) {
      const text = apps[app][0][domain][id];
      for (const [, name] of text.matchAll(PLACEHOLDER)) {
        if (!fields.includes(name)) problems.push(`${file}:${line} missing parameter {${name}} for ${key}`);
      }
    }
  }
  return { keys: used.size, missing: missing.size, namespaces: owners.size };
}
