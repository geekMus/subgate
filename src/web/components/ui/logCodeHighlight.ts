export const RULE_HIGHLIGHT_LINE_LIMIT = 2500;

export type CodeTokenKind =
  | "plain"
  | "time"
  | "comment"
  | "section"
  | "keyword"
  | "key"
  | "operator"
  | "flag"
  | "level-info"
  | "level-success"
  | "level-warn"
  | "level-error"
  | "url"
  | "string"
  | "number";

export type LogTokenKind = CodeTokenKind;

export interface CodeToken {
  kind: CodeTokenKind;
  text: string;
}

export type LogToken = CodeToken;

export type CodeLanguage =
  | "plain"
  | "log"
  | "ini"
  | "json"
  | "shell"
  | "rule"
  | "changelog";

export interface RawLogLine {
  at?: string;
  level?: "info" | "success" | "warn" | "error";
  text: string;
}

const LOG_TOKEN_RE =
  /("(?:\\.|[^"\\])*"|(?:^|(?<=[\s=(\[{,:]))'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)|(https?:\/\/[^\s"'<>)\]]+)|(\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?\b|\b\d{2}:\d{2}:\d{2}(?:\.\d{1,3})?\b)|((?:^|(?<=[\s=(\[{,:]))(?:~\/|\.\.?\/|\/[A-Za-z0-9._-]+)(?:\/[A-Za-z0-9._:@+-]+)*)|(\b(?:INFO|SUCCESS|OK|WARN|WARNING|ERROR|FATAL)\b)|(\b\d+(?:\.\d+)?(?:ms|KB|MB|GB|B|s|%)?\b)/g;

const LEADING_TS_RE =
  /^(\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?)\s+(.*)$/;

const RULE_TOKEN_RE =
  /(https?:\/\/[^\s"'<>)\],]+)|(\b(?:DOMAIN-SUFFIX|DOMAIN-KEYWORD|DOMAIN-REGEX|DOMAIN-WILDCARD|DOMAIN-SET|DOMAIN|IP-CIDR6|IP-CIDR|IP6-CIDR|IP-ASN|SRC-IP-CIDR|SRC-GEOIP|SRC-IP|SRC-PORT|DST-PORT|PROCESS-NAME-REGEX|PROCESS-NAME|PROCESS-PATH-REGEX|PROCESS-PATH|GEOIP|GEOSITE|RULE-SET|RULESET|USER-AGENT|URL-REGEX|AND|OR|NOT|FINAL|MATCH|SUB-RULE|IN-TYPE|IN-PORT|IN-NAME|NETWORK)\b)|(\b(?:no-resolve|force-remote-dns|extended-matching|pre-matching)\b)|((?:\b\d{1,3}(?:\.\d{1,3}){3}(?:\/\d{1,2})?\b)|(?:\b\d+(?:\.\d+)?\b))|([,=])/g;

const JSON_TOKEN_RE =
  /("(?:\\.|[^"\\])*")(\s*:)?|(\b(?:true|false|null)\b)|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)|([{}[\],:])/g;

const SHELL_TOKEN_RE =
  /(#.*$)|("(?:\\.|[^"\\])*"|(?:^|(?<=[\s=(\[{,:]))'(?:\\.|[^'\\])*')|((?:^|(?<=[\s;&|]))(?:docker|compose|sudo|curl|wget|git|bun|npm|cargo|systemctl|sh|bash)\b)|((?:^|(?<=[\s=]))--?[A-Za-z0-9][A-Za-z0-9_-]*)|((?:^|(?<=[\s=(\[{,:]))(?:~\/|\.\.?\/|\/[A-Za-z0-9._-]+)(?:\/[A-Za-z0-9._:@+-]+)*)|(\b(?:ghcr\.io|[a-z0-9.-]+(?:\.[a-z]{2,})|localhost)(?::\d+)?\/[A-Za-z0-9._/-]+(?::[A-Za-z0-9._-]+)?)|(\\\s*$)|(\b\d+(?:\.\d+)?\b)/g;

const CHANGELOG_TOKEN_RE =
  /(`(?:\\.|[^`\\])*`)|(https?:\/\/[^\s"'<>)\]]+)|((?:^|(?<=[\s([\].,;:]))#\d+\b)|(\bv?\d{4}\.\d{2}\.\d{2}(?:\.\d+)?\b|\bv?\d+\.\d+\.\d+(?:[-+][A-Za-z0-9.-]+)?\b)|(\b[0-9a-f]{7,40}\b)/g;

function pushPlain(tokens: CodeToken[], text: string): void {
  if (text) tokens.push({ kind: "plain", text });
}

function classifyLevel(raw: string): CodeTokenKind {
  if (raw === "ERROR" || raw === "FATAL") return "level-error";
  if (raw === "WARN" || raw === "WARNING") return "level-warn";
  if (raw === "SUCCESS" || raw === "OK") return "level-success";
  return "level-info";
}

function detectRawLineLevel(text: string): "info" | "success" | "warn" | "error" | undefined {
  if (/\b(?:ERROR|ERR|FATAL|PANIC|CRITICAL|EXCEPTION)\b|\[error\]/i.test(text)) return "error";
  if (/\b(?:WARN|WARNING)\b|\[warn(?:ing)?\]/i.test(text)) return "warn";
  if (/\b(?:SUCCESS|READY|LISTENING)\b/i.test(text)) return "success";
  return undefined;
}

export function normalizeLogLevel(level?: string): "info" | "success" | "warn" | "error" {
  const lower = (level || "").trim().toLowerCase();
  if (lower === "error" || lower === "err" || lower === "fatal") return "error";
  if (lower === "warn" || lower === "warning") return "warn";
  if (lower === "success" || lower === "ok") return "success";
  return "info";
}

export function formatLogLevelTag(level?: string): string {
  const norm = normalizeLogLevel(level);
  if (norm === "error") return "ERROR";
  if (norm === "warn") return "WARN";
  if (norm === "success") return "SUCCESS";
  return "INFO";
}

export function tokenizeLogLine(text: string): CodeToken[] {
  if (!text) return [];
  const tokens: CodeToken[] = [];
  let cursor = 0;
  LOG_TOKEN_RE.lastIndex = 0;

  let match: RegExpExecArray | null;
  while ((match = LOG_TOKEN_RE.exec(text)) !== null) {
    const start = match.index;
    const matched = match[0];
    if (!matched) {
      LOG_TOKEN_RE.lastIndex += 1;
      continue;
    }
    if (start > cursor) {
      pushPlain(tokens, text.slice(cursor, start));
    }
    let kind: CodeTokenKind = "plain";
    if (match[1] !== undefined) kind = "string";
    else if (match[2] !== undefined || match[4] !== undefined) kind = "url";
    else if (match[3] !== undefined) kind = "time";
    else if (match[5] !== undefined) kind = classifyLevel(match[5]);
    else if (match[6] !== undefined) kind = "number";

    tokens.push({ kind, text: matched });
    cursor = start + matched.length;
  }

  if (cursor < text.length) {
    pushPlain(tokens, text.slice(cursor));
  }
  return tokens;
}

export function parseRawLogLines(raw: string): RawLogLine[] {
  if (!raw) return [];
  const normalized = raw.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const lines = normalized.split("\n");
  if (lines.length > 1 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  return lines.map((line) => {
    const tsMatch = LEADING_TS_RE.exec(line);
    if (tsMatch) {
      const ts = tsMatch[1] ?? "";
      const rest = tsMatch[2] ?? "";
      const timePart = ts.includes("T")
        ? ts.slice(ts.indexOf("T") + 1, ts.indexOf("T") + 9)
        : ts.includes(" ")
          ? ts.slice(ts.indexOf(" ") + 1, ts.indexOf(" ") + 9)
          : ts;
      return {
        at: timePart,
        level: detectRawLineLevel(rest),
        text: rest,
      };
    }
    return {
      level: detectRawLineLevel(line),
      text: line,
    };
  });
}

export function tokenizeRuleLine(text: string): CodeToken[] {
  if (!text) return [];
  const trimmed = text.trimStart();
  if (trimmed.startsWith("#") || trimmed.startsWith(";")) {
    return [{ kind: "comment", text }];
  }
  const tokens: CodeToken[] = [];
  let cursor = 0;
  RULE_TOKEN_RE.lastIndex = 0;

  let match: RegExpExecArray | null;
  while ((match = RULE_TOKEN_RE.exec(text)) !== null) {
    const start = match.index;
    const matched = match[0];
    if (!matched) {
      RULE_TOKEN_RE.lastIndex += 1;
      continue;
    }
    if (start > cursor) pushPlain(tokens, text.slice(cursor, start));
    let kind: CodeTokenKind = "plain";
    if (match[1] !== undefined) kind = "url";
    else if (match[2] !== undefined) kind = "keyword";
    else if (match[3] !== undefined) kind = "flag";
    else if (match[4] !== undefined) kind = "number";
    else if (match[5] !== undefined) kind = "operator";
    tokens.push({ kind, text: matched });
    cursor = start + matched.length;
  }

  if (cursor < text.length) pushPlain(tokens, text.slice(cursor));
  return tokens;
}

export function tokenizeIniLine(text: string): CodeToken[] {
  if (!text) return [];
  const trimmed = text.trim();
  if (!trimmed) return [{ kind: "plain", text }];
  if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
    return [{ kind: "section", text }];
  }
  if (trimmed.startsWith(";") || trimmed.startsWith("#")) {
    return [{ kind: "comment", text }];
  }
  const eqIdx = text.indexOf("=");
  if (eqIdx > 0) {
    const key = text.slice(0, eqIdx);
    const val = text.slice(eqIdx + 1);
    return [
      { kind: "key", text: key },
      { kind: "operator", text: "=" },
      ...tokenizeRuleLine(val),
    ];
  }
  return tokenizeRuleLine(text);
}

export function tokenizeJsonLine(text: string): CodeToken[] {
  if (!text) return [];
  const tokens: CodeToken[] = [];
  let cursor = 0;
  JSON_TOKEN_RE.lastIndex = 0;

  let match: RegExpExecArray | null;
  while ((match = JSON_TOKEN_RE.exec(text)) !== null) {
    const start = match.index;
    const matched = match[0];
    if (!matched) {
      JSON_TOKEN_RE.lastIndex += 1;
      continue;
    }
    if (start > cursor) pushPlain(tokens, text.slice(cursor, start));

    if (match[1] !== undefined) {
      if (match[2] !== undefined) {
        tokens.push({ kind: "key", text: match[1] });
        const colonIdx = match[2].indexOf(":");
        if (colonIdx > 0) pushPlain(tokens, match[2].slice(0, colonIdx));
        tokens.push({ kind: "operator", text: ":" });
      } else {
        tokens.push({ kind: "string", text: match[1] });
      }
    } else if (match[3] !== undefined) {
      tokens.push({ kind: "keyword", text: matched });
    } else if (match[4] !== undefined) {
      tokens.push({ kind: "number", text: matched });
    } else if (match[5] !== undefined) {
      tokens.push({ kind: "operator", text: matched });
    } else {
      pushPlain(tokens, matched);
    }

    cursor = start + matched.length;
  }

  if (cursor < text.length) pushPlain(tokens, text.slice(cursor));
  return tokens;
}

export function tokenizeShellLine(text: string): CodeToken[] {
  if (!text) return [];
  const trimmed = text.trimStart();
  if (trimmed.startsWith("#")) {
    return [{ kind: "comment", text }];
  }
  const tokens: CodeToken[] = [];
  let cursor = 0;
  SHELL_TOKEN_RE.lastIndex = 0;

  let match: RegExpExecArray | null;
  while ((match = SHELL_TOKEN_RE.exec(text)) !== null) {
    const start = match.index;
    const matched = match[0];
    if (!matched) {
      SHELL_TOKEN_RE.lastIndex += 1;
      continue;
    }
    if (start > cursor) pushPlain(tokens, text.slice(cursor, start));
    let kind: CodeTokenKind = "plain";
    if (match[1] !== undefined) kind = "comment";
    else if (match[2] !== undefined) kind = "string";
    else if (match[3] !== undefined) kind = "keyword";
    else if (match[4] !== undefined) kind = "flag";
    else if (match[5] !== undefined || match[6] !== undefined) kind = "url";
    else if (match[7] !== undefined) kind = "operator";
    else if (match[8] !== undefined) kind = "number";
    tokens.push({ kind, text: matched });
    cursor = start + matched.length;
  }

  if (cursor < text.length) pushPlain(tokens, text.slice(cursor));
  return tokens;
}

export function tokenizeChangelogLine(text: string): CodeToken[] {
  if (!text) return [];
  const headingMatch = /^(\s{0,3}#{1,6}\s+)(.*)$/.exec(text);
  if (headingMatch) {
    return [
      { kind: "section", text: headingMatch[1] ?? "" },
      { kind: "section", text: headingMatch[2] ?? "" },
    ];
  }
  const bulletMatch = /^(\s*[-*]\s+)(.*)$/.exec(text);
  if (bulletMatch) {
    return [
      { kind: "operator", text: bulletMatch[1] ?? "" },
      ...tokenizeChangelogInline(bulletMatch[2] ?? ""),
    ];
  }
  return tokenizeChangelogInline(text);
}

function tokenizeChangelogInline(text: string): CodeToken[] {
  if (!text) return [];
  const tokens: CodeToken[] = [];
  let cursor = 0;
  CHANGELOG_TOKEN_RE.lastIndex = 0;

  let match: RegExpExecArray | null;
  while ((match = CHANGELOG_TOKEN_RE.exec(text)) !== null) {
    const start = match.index;
    const matched = match[0];
    if (!matched) {
      CHANGELOG_TOKEN_RE.lastIndex += 1;
      continue;
    }
    if (start > cursor) pushPlain(tokens, text.slice(cursor, start));
    let kind: CodeTokenKind = "plain";
    if (match[1] !== undefined) kind = "string";
    else if (match[2] !== undefined) kind = "url";
    else if (match[3] !== undefined) kind = "keyword";
    else if (match[4] !== undefined) kind = "number";
    else if (match[5] !== undefined) kind = "flag";
    tokens.push({ kind, text: matched });
    cursor = start + matched.length;
  }

  if (cursor < text.length) pushPlain(tokens, text.slice(cursor));
  return tokens;
}

export function tokenizeRuleSetLine(
  text: string,
  behavior: "classical" | "domain" | "ipcidr",
): CodeToken[] {
  if (!text) return [];
  const trimmedStart = text.trimStart();
  if (
    trimmedStart.startsWith("#") ||
    trimmedStart.startsWith(";") ||
    trimmedStart.startsWith("//")
  ) {
    return [{ kind: "comment", text }];
  }
  const commentIdx = text.indexOf(" #");
  const codePart = commentIdx >= 0 ? text.slice(0, commentIdx) : text;
  const commentPart = commentIdx >= 0 ? text.slice(commentIdx) : "";
  const tokens: CodeToken[] = [];

  if (behavior === "domain") {
    const match = /^(\s*)(\+\.|\*\.|\.)?(.*)$/.exec(codePart);
    if (match) {
      if (match[1]) tokens.push({ kind: "plain", text: match[1] });
      if (match[2]) tokens.push({ kind: "flag", text: match[2] });
      if (match[3]) tokens.push({ kind: "url", text: match[3] });
    } else {
      pushPlain(tokens, codePart);
    }
  } else if (behavior === "ipcidr") {
    const slashIdx = codePart.indexOf("/");
    if (slashIdx >= 0) {
      const ipPart = codePart.slice(0, slashIdx);
      const maskPart = codePart.slice(slashIdx + 1);
      tokens.push({ kind: "number", text: ipPart });
      tokens.push({ kind: "operator", text: "/" });
      tokens.push({ kind: "flag", text: maskPart });
    } else {
      tokens.push({ kind: "number", text: codePart });
    }
  } else {
    tokens.push(...tokenizeRuleLine(codePart));
  }

  if (commentPart) {
    tokens.push({ kind: "comment", text: commentPart });
  }
  return tokens;
}

export function tokenizeByLanguage(text: string, language: CodeLanguage): CodeToken[] {
  if (!text) return [];
  switch (language) {
    case "log":
      return tokenizeLogLine(text);
    case "ini":
      return tokenizeIniLine(text);
    case "json":
      return tokenizeJsonLine(text);
    case "shell":
      return tokenizeShellLine(text);
    case "rule":
      return tokenizeRuleLine(text);
    case "changelog":
      return tokenizeChangelogLine(text);
    default:
      return [{ kind: "plain", text }];
  }
}

export function httpStatusTone(status?: number): "success" | "warn" | "error" | "info" {
  if (typeof status !== "number" || !Number.isFinite(status) || status <= 0) return "info";
  if (status >= 500) return "error";
  if (status >= 400) return "warn";
  if (status >= 200 && status < 300) return "success";
  return "info";
}
