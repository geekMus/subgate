import { describe, expect, test } from "bun:test";
import {
  formatLogLevelTag,
  httpStatusTone,
  normalizeLogLevel,
  tokenizeLogLine,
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
});
