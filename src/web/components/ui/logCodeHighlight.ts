export type LogTokenKind =
  | "plain"
  | "time"
  | "level-info"
  | "level-success"
  | "level-warn"
  | "level-error"
  | "url"
  | "string"
  | "number";

export interface LogToken {
  kind: LogTokenKind;
  text: string;
}

const LOG_TOKEN_RE =
  /("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)|(https?:\/\/[^\s"'<>)\]]+)|(\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?\b|\b\d{2}:\d{2}:\d{2}(?:\.\d{1,3})?\b)|((?:^|(?<=[\s=(\[{,:]))(?:~\/|\.\.?\/|\/[A-Za-z0-9._-]+)(?:\/[A-Za-z0-9._:@+-]+)*)|(\b(?:INFO|SUCCESS|OK|WARN|WARNING|ERROR|FATAL)\b)|(\b\d+(?:\.\d+)?(?:ms|KB|MB|GB|B|s|%)?\b)/g;

function classifyLevel(raw: string): LogTokenKind {
  if (raw === "ERROR" || raw === "FATAL") return "level-error";
  if (raw === "WARN" || raw === "WARNING") return "level-warn";
  if (raw === "SUCCESS" || raw === "OK") return "level-success";
  return "level-info";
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

export function tokenizeLogLine(text: string): LogToken[] {
  if (!text) return [];
  const tokens: LogToken[] = [];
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
      tokens.push({ kind: "plain", text: text.slice(cursor, start) });
    }
    let kind: LogTokenKind = "plain";
    if (match[1] !== undefined) kind = "string";
    else if (match[2] !== undefined || match[4] !== undefined) kind = "url";
    else if (match[3] !== undefined) kind = "time";
    else if (match[5] !== undefined) kind = classifyLevel(match[5]);
    else if (match[6] !== undefined) kind = "number";

    tokens.push({ kind, text: matched });
    cursor = start + matched.length;
  }

  if (cursor < text.length) {
    tokens.push({ kind: "plain", text: text.slice(cursor) });
  }
  return tokens;
}

export function httpStatusTone(status?: number): "success" | "warn" | "error" | "info" {
  if (typeof status !== "number" || !Number.isFinite(status) || status <= 0) return "info";
  if (status >= 500) return "error";
  if (status >= 400) return "warn";
  if (status >= 200 && status < 300) return "success";
  return "info";
}
