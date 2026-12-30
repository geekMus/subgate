import fs from "node:fs";
import path from "node:path";
import { HAN, problems, rel, root } from "./context";
import { lexRust, unescapeRustLiteral } from "./rustLexer";

type BackendEntry = { zh: string; en: string };
const dir = path.join(root, "server", "i18n");
const rust = fs.readFileSync(path.join(root, "server", "i18n.rs"), "utf8");
const catalogs = [...rust.matchAll(/include_str!\("i18n\/([\w-]+\.json)"\)/g)].map(m => m[1]);
for (const file of fs.readdirSync(dir)) {
  if (file.endsWith(".json") && !catalogs.includes(file)) problems.push(`unregistered server catalog: ${file}`);
}
const backendEntries = catalogs.flatMap(name => JSON.parse(fs.readFileSync(path.join(dir, name), "utf8")) as BackendEntry[]);
const backendMap = new Map<string, string>();
for (const entry of backendEntries) {
  if (!entry || typeof entry.zh !== "string" || typeof entry.en !== "string" || !entry.zh || !entry.en.trim()) {
    problems.push("server/i18n contains an empty entry");
    continue;
  }
  if (backendMap.has(entry.zh)) problems.push("duplicate backend translation key: " + JSON.stringify(entry.zh));
  backendMap.set(entry.zh, entry.en);
  if (HAN.test(entry.en)) {
    problems.push("backend dictionary: Chinese left in English translation for " + JSON.stringify(entry.zh));
  }
  const zTokens = entry.zh.match(/\{[^{}]+\}/g) || [];
  const eTokens = entry.en.match(/\{[^{}]+\}/g) || [];
  if (zTokens.join("|") !== eTokens.join("|")) {
    problems.push("backend dictionary placeholder mismatch for " + JSON.stringify(entry.zh) + ": [" + zTokens.join(",") + "] -> [" + eTokens.join(",") + "]");
  }
}

const rustFiles: string[] = [];
function walkRust(dir: string) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, entry.name);
    if (entry.isDirectory()) walkRust(p);
    else if (entry.name.endsWith(".rs")) rustFiles.push(p);
  }
}
// Detect only external modules that Rust actually guards with #[cfg(test)].
// A production file named tests.rs must still be scanned when not guarded.
function isExternalTest(file: string): boolean {
  if (path.basename(file) !== "tests.rs") return false;
  const dir = path.dirname(file);
  return [dir + ".rs", path.join(dir, "mod.rs")].some(parent =>
    fs.existsSync(parent) && /^\s*#\[cfg\(test\)\]\s*mod\s+tests\s*;/m.test(fs.readFileSync(parent, "utf8")),
  );
}
walkRust(path.join(root, "server"));
let rustLiteralCount = 0;
let rustMissing = 0;
for (const file of rustFiles) {
  // The gateway test suite is an external #[cfg(test)] module.
  const sourcePath = rel(file);
  if (sourcePath === "server/i18n.rs" || isExternalTest(file) || sourcePath.startsWith("server/app/tests/")) continue;
  const source = fs.readFileSync(file, "utf8");
  const tokens = lexRust(source);
  const skip = new Uint8Array(tokens.length);
  for (let i = 0; i < tokens.length; i++) {
    if ((tokens[i].value !== "mod" && tokens[i].value !== "fn") || tokens[i].type !== "ident") continue;
    let isTestCfg = false;
    for (let k = i - 1; k >= Math.max(0, i - 12); k--) {
      if (tokens[k].value !== "]") continue;
      let j = k - 1;
      while (j >= 0 && tokens[j].value !== "[") j--;
      if (j > 0 && tokens[j - 1].value === "#") {
        const attr = tokens.slice(j + 1, k).map((tok) => tok.value).join("");
        if (attr.includes("cfg(test)")) { isTestCfg = true; break; }
      }
    }
    if (!isTestCfg) continue;
    if (tokens[i].value === "mod" && tokens[i + 2]?.value === ";") continue;
    let open = i + 1;
    while (open < tokens.length && tokens[open].value !== "{") open++;
    if (open >= tokens.length) continue;
    let depth = 0, end = open;
    for (let j = open; j < tokens.length; j++) {
      if (tokens[j].value === "{") depth++;
      else if (tokens[j].value === "}") { depth--; if (depth === 0) { end = j; break; } }
    }
    for (let j = i; j <= end; j++) skip[j] = 1;
  }
  for (let i = 0; i < tokens.length; i++) {
    if (skip[i] || tokens[i].type !== "str" || !HAN.test(tokens[i].value)) continue;
    const normalized = unescapeRustLiteral(tokens[i].value);
    if (!HAN.test(normalized)) continue;
    rustLiteralCount++;
    if (
      rel(file) === "server/public_error.rs" ||
      rel(file) === "server/net_guard.rs" ||
      rel(file) === "server/guard.rs"
    ) {
      problems.push("hardcoded Chinese is forbidden in " + rel(file) + ":" + tokens[i].line + ": " + JSON.stringify(normalized));
      continue;
    }
    if (!backendMap.has(normalized)) {
      rustMissing++;
      problems.push("missing backend translation for " + JSON.stringify(normalized) + " (" + rel(file) + ":" + tokens[i].line + ")");
    }
  }
}

// Verify every PublicErrorCode string in server/public_error.rs is mapped in src/public/errorMessages.ts.
const publicErrorRs = fs.readFileSync(path.join(root, "server", "public_error.rs"), "utf8");
const publicErrorTs = fs.readFileSync(path.join(root, "src", "public", "errorMessages.ts"), "utf8");
const asStrBlock = publicErrorRs.match(/pub fn as_str\(self\) -> &'static str \{([\s\S]*?)\n    \}/);
if (!asStrBlock) {
  problems.push("cannot locate PublicErrorCode::as_str in server/public_error.rs");
} else {
  const codeMatches = [...asStrBlock[1].matchAll(/=> "([a-z0-9_]+)"/g)].map((m) => m[1]);
  for (const code of codeMatches) {
    if (!publicErrorTs.includes(`case "${code}":`)) {
      problems.push(`missing frontend public error mapping for code "${code}" in src/public/errorMessages.ts`);
    }
  }
}

export { backendMap, rustLiteralCount, rustMissing };
