import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { parse as parseSfc } from "@vue/compiler-sfc";
import { parse as parseTemplate } from "@vue/compiler-dom";
import { HAN, problems, root, rel } from "./context";

const srcRoot = path.join(root, "src");

export type KeyUse = { key: string; fields?: string[]; file: string; line: number; app: "web" | "public" | "shared" };
export const keyUses: KeyUse[] = [];

function isI18nInfra(file: string): boolean {
  return /^src\/(shared|web|public)\/i18n(\.ts|\/)/.test(rel(file));
}
function appForFile(file: string): KeyUse["app"] {
  const p = rel(file);
  // The public app also imports these admin components and helpers.
  if (/^src\/web\/(components\/(ui\/LocaleToggle\.vue|rule-inspect\/)|ruleCenterUi\.ts|project\.ts)/.test(p)) return "shared";
  if (p.startsWith("src/public/")) return "public";
  if (p.startsWith("src/shared/")) return "shared";
  return "web";
}

function hasHanInTemplateExpression(node: ts.TemplateExpression): boolean {
  return [node.head.text, ...node.templateSpans.map((span) => span.literal.text)].some((x) => HAN.test(x));
}

function scanTs(code: string, file: string, baseLine: number, where: string) {
  const sf = ts.createSourceFile(file + ".ts", code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const app = appForFile(file);
  function addProblem(node: ts.Node, msg: string) {
    const line = baseLine + sf.getLineAndCharacterOfPosition(node.getStart(sf)).line;
    problems.push(rel(file) + ":" + line + " [" + where + "] " + msg);
  }
  function visit(node: ts.Node) {
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression)
      && (node.expression.text === "t" || node.expression.text === "literalMessage")) {
      const literal = node.expression.text === "literalMessage";
      const arg = node.arguments[0];
      if (!arg || !(ts.isStringLiteral(arg) || ts.isNoSubstitutionTemplateLiteral(arg))) {
        addProblem(node, "message key must be a string literal");
      } else {
        const params = node.arguments[1];
        // Only static object literals can be checked without evaluating user code.
        let fields: string[] | undefined;
        if (!literal && !params) fields = [];
        if (params && ts.isObjectLiteralExpression(params)) {
          const names = params.properties.map(p => p.name);
          if (names.every(n => n && (ts.isIdentifier(n) || ts.isStringLiteral(n)))) {
            fields = names.map(n => n!.getText(sf).replace(/^["']|["']$/g, ""));
          }
        }
        keyUses.push({
          key: arg.text, fields, app, file: rel(file),
          line: baseLine + sf.getLineAndCharacterOfPosition(node.getStart(sf)).line,
        });
      }
    }
    if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
      if (HAN.test(node.text)) {
        addProblem(node, "hardcoded Chinese string: " + JSON.stringify(node.text.slice(0, 80)));
      }
      return;
    }
    if (ts.isTemplateExpression(node)) {
      if (hasHanInTemplateExpression(node)) addProblem(node, "Chinese inside template expression: " + JSON.stringify(node.getText(sf).slice(0, 80)));
      for (const span of node.templateSpans) visit(span.expression);
      return;
    }
    ts.forEachChild(node, visit);
  }
  visit(sf);
}

function scanTemplateExpr(code: string, file: string, absOffset: number, tplContent: string, tplBaseLine: number, kind: string) {
  if (!HAN.test(code) && !/\b(?:t|literalMessage)\s*\(/.test(code)) return;
  const startLine = tplBaseLine + tplContent.slice(0, absOffset).split(/\r?\n/).length - 1;
  scanTs("(" + code + ")", file, startLine, kind);
}

const files: string[] = [];
function walk(dir: string) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p);
    else if (/\.(vue|ts|html)$/.test(e.name)) files.push(p);
  }
}
walk(srcRoot);

export let scannedFiles = 0;
for (const file of files) {
  if (isI18nInfra(file)) continue;
  scannedFiles++;
  const raw = fs.readFileSync(file, "utf8");
  if (file.endsWith(".vue")) {
    const { descriptor } = parseSfc(raw, { filename: file });
    for (const block of [descriptor.script, descriptor.scriptSetup]) {
      if (block) scanTs(block.content, file, block.loc.start.line, block === descriptor.scriptSetup ? "script-setup" : "script");
    }
    if (descriptor.template) {
      const tpl = descriptor.template;
      const tplBaseLine = tpl.loc.start.line;
      const ast = parseTemplate(tpl.content, { comments: false });
      function walkNode(node: any) {
        if (!node) return;
        if (node.type === 0) { node.children?.forEach(walkNode); return; }
        if (node.type === 2) {
          if (HAN.test(node.content)) {
            const line = tplBaseLine + tpl.content.slice(0, node.loc.start.offset).split(/\r?\n/).length - 1;
            problems.push(rel(file) + ":" + line + " [template-text] hardcoded Chinese text: " + JSON.stringify(node.content.trim().slice(0, 80)));
          }
          return;
        }
        if (node.type === 5 && node.content) {
          scanTemplateExpr(node.content.content, file, node.content.loc.start.offset, tpl.content, tplBaseLine, "interpolation");
          return;
        }
        if (node.type === 1) {
          for (const p of node.props || []) {
            if (p.type === 6 && p.value && HAN.test(p.value.content)) {
              const line = tplBaseLine + tpl.content.slice(0, p.loc.start.offset).split(/\r?\n/).length - 1;
              problems.push(rel(file) + ":" + line + " [template-attr] hardcoded Chinese attribute " + p.name + ": " + JSON.stringify(p.value.content.slice(0, 80)));
            } else if (p.type === 7 && p.exp) {
              scanTemplateExpr(p.exp.content, file, p.exp.loc.start.offset, tpl.content, tplBaseLine, "directive-" + p.name);
            }
          }
          node.children?.forEach(walkNode);
          return;
        }
        if (node.type === 8) {
          for (const c of node.children || []) if (typeof c !== "string") walkNode(c);
        }
      }
      walkNode(ast);
    }
    for (const style of descriptor.styles) {
      if (/content\s*:\s*["'][^"']*\p{Script=Han}/u.test(style.content)) {
        problems.push(rel(file) + " [style] Chinese in CSS content");
      }
    }
  } else if (file.endsWith(".ts")) {
    scanTs(raw, file, 1, "ts");
  } else if (file.endsWith(".html")) {
    // Static HTML keeps Chinese as the default (zh) bootstrap title/description; English is applied at runtime.
    const stripped = raw
      .replace(/<!--[\s\S]*?-->/g, "")
      .replace(/<script[\s\S]*?<\/script>/gi, "");
    stripped.split(/\r?\n/).forEach((line, i) => {
      if (/<(title|meta\b)/i.test(line)) return;
      if (HAN.test(line)) problems.push(rel(file) + ":" + (i + 1) + " [html] hardcoded Chinese: " + JSON.stringify(line.trim().slice(0, 100)));
    });
  }
}
