import { describe, expect, test } from "bun:test";
import {
  formatLogLevelTag,
  httpStatusTone,
  normalizeLogLevel,
  parseRawLogLines,
  tokenizeChangelogLine,
  tokenizeIniLine,
  tokenizeJsonLine,
  tokenizeLogLine,
  tokenizeRuleLine,
  tokenizeShellLine,
} from "../src/web/components/ui/logCodeHighlight";

describe("logCodeHighlight", () => {
  test("tokenizes timestamps, levels, urls, paths, quoted strings, and numbers losslessly", () => {
    const line =
      '2026-12-29T12:34:56Z INFO fetched https://example.com/sub?a=1 into /var/lib/subgate/app.ini "ok" in 128ms';
    const tokens = tokenizeLogLine(line);
    expect(tokens.map((item) => item.text).join("")).toBe(line);
    expect(tokens.find((item) => item.kind === "time")?.text).toBe("2026-12-29T12:34:56Z");
    expect(tokens.find((item) => item.kind === "level-info")?.text).toBe("INFO");
    expect(tokens.filter((item) => item.kind === "url").map((item) => item.text)).toEqual([
      "https://example.com/sub?a=1",
      "/var/lib/subgate/app.ini",
    ]);
    expect(tokens.find((item) => item.kind === "string")?.text).toBe('"ok"');
    expect(tokens.find((item) => item.kind === "number")?.text).toBe("128ms");
  });

  test("does not treat English apostrophes as single-quoted strings", () => {
    const line = "can't reach server, won't retry after 3s";
    const tokens = tokenizeLogLine(line);
    expect(tokens.map((item) => item.text).join("")).toBe(line);
    expect(tokens.filter((item) => item.kind === "string")).toEqual([]);
    expect(tokens.find((item) => item.kind === "number")?.text).toBe("3s");
  });

  test("normalizes log levels and formats level tags", () => {
    expect(normalizeLogLevel("error")).toBe("error");
    expect(normalizeLogLevel("WARN")).toBe("warn");
    expect(normalizeLogLevel("success")).toBe("success");
    expect(normalizeLogLevel("unknown")).toBe("info");
    expect(formatLogLevelTag("error")).toBe("ERROR");
    expect(formatLogLevelTag("warn")).toBe("WARN");
    expect(formatLogLevelTag("success")).toBe("SUCCESS");
    expect(formatLogLevelTag("info")).toBe("INFO");
  });

  test("handles empty line cleanly", () => {
    expect(tokenizeLogLine("")).toEqual([]);
  });

  test("classifies HTTP status codes into semantic tones", () => {
    expect(httpStatusTone(200)).toBe("success");
    expect(httpStatusTone(204)).toBe("success");
    expect(httpStatusTone(302)).toBe("info");
    expect(httpStatusTone(404)).toBe("warn");
    expect(httpStatusTone(429)).toBe("warn");
    expect(httpStatusTone(500)).toBe("error");
    expect(httpStatusTone(502)).toBe("error");
    expect(httpStatusTone(0)).toBe("info");
    expect(httpStatusTone(undefined)).toBe("info");
  });

  test("parses raw container log lines with optional timestamp and level detection", () => {
    const raw =
      "2026-12-29T10:11:12.345Z server listening on :25500\nplain line\nWARN slow upstream\nERROR failed to bind\n";
    const lines = parseRawLogLines(raw);
    expect(lines).toHaveLength(4);
    expect(lines[0]).toEqual({ at: "10:11:12", level: "success", text: "server listening on :25500" });
    expect(lines[1]).toEqual({ level: undefined, text: "plain line" });
    expect(lines[2]).toEqual({ level: "warn", text: "WARN slow upstream" });
    expect(lines[3]).toEqual({ level: "error", text: "ERROR failed to bind" });
  });

  test("tokenizes INI lines losslessly", () => {
    expect(tokenizeIniLine("[custom]")).toEqual([{ kind: "section", text: "[custom]" }]);
    expect(tokenizeIniLine("; comment")).toEqual([{ kind: "comment", text: "; comment" }]);
    const kv = "ruleset=Proxy,https://example.com/list.txt,28800";
    const kvTokens = tokenizeIniLine(kv);
    expect(kvTokens.map((t) => t.text).join("")).toBe(kv);
    expect(kvTokens[0]).toEqual({ kind: "key", text: "ruleset" });
    expect(kvTokens.find((t) => t.kind === "url")?.text).toBe("https://example.com/list.txt");
    expect(kvTokens.find((t) => t.kind === "number")?.text).toBe("28800");
  });

  test("tokenizes JSON lines losslessly", () => {
    const line = '  "enabled": true, "count": 42, "name": "test"';
    const tokens = tokenizeJsonLine(line);
    expect(tokens.map((t) => t.text).join("")).toBe(line);
    expect(tokens.filter((t) => t.kind === "key").map((t) => t.text)).toEqual([
      '"enabled"',
      '"count"',
      '"name"',
    ]);
    expect(tokens.find((t) => t.kind === "keyword")?.text).toBe("true");
    expect(tokens.find((t) => t.kind === "number")?.text).toBe("42");
    expect(tokens.find((t) => t.kind === "string")?.text).toBe('"test"');
  });

  test("tokenizes shell lines losslessly", () => {
    const line = "docker compose up -d --pull=always ghcr.io/geekmus/subgate:latest \\";
    const tokens = tokenizeShellLine(line);
    expect(tokens.map((t) => t.text).join("")).toBe(line);
    expect(tokens.filter((t) => t.kind === "keyword").map((t) => t.text)).toEqual([
      "docker",
      "compose",
    ]);
    expect(tokens.filter((t) => t.kind === "flag").map((t) => t.text)).toEqual(["-d", "--pull"]);
    expect(tokens.find((t) => t.kind === "url")?.text).toBe("ghcr.io/geekmus/subgate:latest");
  });

  test("tokenizes rule lines losslessly", () => {
    const line = "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve";
    const tokens = tokenizeRuleLine(line);
    expect(tokens.map((t) => t.text).join("")).toBe(line);
    expect(tokens.find((t) => t.kind === "keyword")?.text).toBe("IP-CIDR");
    expect(tokens.find((t) => t.kind === "number")?.text).toBe("192.168.0.0/16");
    expect(tokens.find((t) => t.kind === "flag")?.text).toBe("no-resolve");
  });

  test("tokenizes changelog lines losslessly", () => {
    const heading = "## What's Changed";
    expect(tokenizeChangelogLine(heading).map((t) => t.text).join("")).toBe(heading);
    const bullet = "- fix(rules): update `raw` URL (#147) abc1234 https://example.com";
    const tokens = tokenizeChangelogLine(bullet);
    expect(tokens.map((t) => t.text).join("")).toBe(bullet);
    expect(tokens.find((t) => t.kind === "string")?.text).toBe("`raw`");
    expect(tokens.find((t) => t.kind === "keyword")?.text).toBe("#147");
    expect(tokens.find((t) => t.kind === "flag")?.text).toBe("abc1234");
    expect(tokens.find((t) => t.kind === "url")?.text).toBe("https://example.com");
  });
});
