// Generate the public v1 index from independent packages. The index remains
// readable by older gateways that download rules/catalog.json directly.
import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "..", "rules");
const indexPath = join(root, "catalog.json");
const packages = join(root, "presets");
const text = (path: string) => readFileSync(path, "utf8").replace(/\r\n?/g, "\n");
const digest = (body: string) => createHash("sha256").update(body).digest("hex");
const items = [];
const ruleSets = [];
let defaultRuleId = "";
let totalBytes = 0;

for (const id of readdirSync(packages).sort()) {
  const dir = join(packages, id);
  const files = readdirSync(dir);
  const route = files.includes("routing.ini");
  const filename = route ? "routing.ini" : "rules.list";
  if (!files.includes("manifest.json") || !files.includes(filename) || files.length !== 2) {
    throw new Error(id + " 需要 manifest.json 和一份 routing.ini 或 rules.list");
  }
  // Reserve room for the development channel suffix and legacy built-in IDs.
  if (!/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(id) || id.length > (route ? 43 : 59) ||
      ["default", "subgate-default", "subgate-direct", "subgate-online-full-cf", "geosite-cn"].includes(id)) {
    throw new Error("请使用与内容对应的短横线分隔 ID，当前 ID 无效或已保留 " + id);
  }
  const manifest = JSON.parse(text(join(dir, "manifest.json")));
  const { name, description = "", kind = "full", tags = [], behavior, primary } = manifest;
  const keys = route ? ["name", "description", "kind", "tags", "primary"] : ["name", "description", "behavior"];
  const unknown = Object.keys(manifest).filter((key) => !keys.includes(key));
  if (unknown.length) throw new Error(id + " 未知字段 " + unknown.join(", "));
  if (typeof name !== "string" || !name.trim() || name !== name.trim() || [...name].length > 120 ||
      typeof description !== "string" || [...description].length > 240) {
    throw new Error(id + " 需要有效的名称和说明");
  }
  const file = ["presets", id, filename].join("/");
  const content = text(join(dir, filename));
  const bytes = Buffer.byteLength(content);
  totalBytes += bytes;
  if (!content.trim() || bytes > (route ? 2 : 1) * 1024 * 1024) {
    throw new Error(file + " 为空或超过大小限制");
  }
  const sha256 = digest(content);
  if (route) {
    if (typeof kind !== "string" || !Array.isArray(tags) || tags.some((tag) =>
      !tag?.text?.trim() || !/^#[0-9a-f]{6}$/i.test(tag.color))) {
      throw new Error(id + " 需要有效的规则类型和标签");
    }
    if (primary !== undefined && typeof primary !== "boolean") throw new Error(id + " primary 必须是布尔值");
    if (primary) {
      if (defaultRuleId) throw new Error("只能有一份首装分流规则");
      defaultRuleId = id;
    }
    const references = content.matchAll(/^\s*ruleset\s*=\s*[^,\n]+,\s*ruleset:([^\s,]+)\s*$/gm);
    const dependencies = [...new Set(Array.from(references, (match) => match[1]!))].sort();
    items.push({ id, label: name, description, file, sha256, kind, tags, dependencies });
  } else {
    if (!["classical", "domain", "ipcidr"].includes(behavior)) throw new Error(id + " 缺少有效的 behavior");
    ruleSets.push({ id, name, description, behavior, file, sha256 });
  }
}

if (!defaultRuleId) throw new Error("请在一份分流规则中指定 primary");
if (items.length > 100 || ruleSets.length > 100 || totalBytes > 16 * 1024 * 1024) {
  throw new Error("预设数量或总体积超限");
}
const ids = new Set(ruleSets.map((set) => set.id));
for (const item of items) {
  for (const id of item.dependencies) {
    if (!ids.has(id)) throw new Error(item.id + " 引用的规则集不存在 " + id);
  }
}

const previous = existsSync(indexPath) ? text(indexPath) : "";
const updatedAt = previous && JSON.parse(previous).updatedAt;
function index(timestamp: number) {
  return JSON.stringify({ schemaVersion: 1, updatedAt: timestamp, defaultRuleId, items, ruleSets }, null, 2) + "\n";
}
if (!Number.isSafeInteger(updatedAt) || updatedAt <= 0 || previous !== index(updatedAt)) {
  if (process.argv.includes("--check")) throw new Error("预设清单有变更，请运行 bun run rules:catalog");
  writeFileSync(indexPath, index(Date.now()));
}
console.log("规则清单已核对，分流规则 %d 份，规则集 %d 份", items.length, ruleSets.length);
