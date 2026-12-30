export function unescapeRustLiteral(literal: string): string {
  let s = literal;
  if (s.startsWith("b\"")) s = s.slice(1);
  const rawMatch = /^r(#*)"/.exec(s);
  if (rawMatch) {
    const hashes = rawMatch[1];
    return s.slice(rawMatch[0].length, s.length - (1 + hashes.length));
  }
  if (s.startsWith("\"")) s = s.slice(1, -1);
  let out = "";
  for (let i = 0; i < s.length; i++) {
    if (s[i] !== "\\") { out += s[i]; continue; }
    const c = s[++i];
    if (c === "n") out += "\n";
    else if (c === "r") out += "\r";
    else if (c === "t") out += "\t";
    else if (c === "\"") out += "\"";
    else if (c === "\\") out += "\\";
    else if (c === "u" && s[i + 1] === "{") {
      const end = s.indexOf("}", i + 2);
      const code = parseInt(s.slice(i + 2, end), 16);
      out += String.fromCodePoint(code);
      i = end;
    } else out += c;
  }
  return out.replace(/\{\{/g, "{").replace(/\}\}/g, "}");
}

type RustTok = { type: "str" | "punct" | "ident" | "other"; value: string; line: number };
export function lexRust(source: string): RustTok[] {
  const tokens: RustTok[] = [];
  let i = 0, line = 1;
  const n = source.length;
  while (i < n) {
    const c = source[i], d = source[i + 1];
    if (c === "\n") { line++; i++; continue; }
    if (c === " " || c === "\t" || c === "\r") { i++; continue; }
    if (c === "/" && d === "/") { while (i < n && source[i] !== "\n") i++; continue; }
    if (c === "/" && d === "*") {
      i += 2; let depth = 1;
      while (i < n && depth > 0) {
        if (source[i] === "/" && source[i + 1] === "*") { depth++; i += 2; }
        else if (source[i] === "*" && source[i + 1] === "/") { depth--; i += 2; }
        else { if (source[i] === "\n") line++; i++; }
      }
      continue;
    }
    if (c === "r" && (d === "\"" || d === "#" || d === "b") && !/[A-Za-z0-9_]/.test(source[i - 1] || "")) {
      let j = i + 1;
      if (source[j] === "b") j++;
      let hashes = 0;
      while (source[j] === "#") { hashes++; j++; }
      if (source[j] === "\"") {
        const start = i; const startLine = line; j++;
        const close = "\"" + "#".repeat(hashes);
        while (j < n && !source.startsWith(close, j)) { if (source[j] === "\n") line++; j++; }
        j += 1 + hashes;
        tokens.push({ type: "str", value: source.slice(start, Math.min(j, start + 800)), line: startLine });
        i = j; continue;
      }
    }
    if (c === "b" && d === "\"") {
      const start = i; const startLine = line; i += 2;
      while (i < n) { if (source[i] === "\\") i += 2; else if (source[i] === "\"") { i++; break; } else { if (source[i] === "\n") line++; i++; } }
      tokens.push({ type: "str", value: source.slice(start, i), line: startLine });
      continue;
    }
    if (c === "\"") {
      const start = i; const startLine = line; i++;
      while (i < n) { if (source[i] === "\\") i += 2; else if (source[i] === "\"") { i++; break; } else { if (source[i] === "\n") line++; i++; } }
      tokens.push({ type: "str", value: source.slice(start, i), line: startLine });
      continue;
    }
    if (c === "'") {
      if (source[i + 1] === "\\") {
        let j = i + 2; while (j < n && source[j] !== "'" && j - i < 10) j++;
        if (source[j] === "'") { i = j + 1; continue; }
      } else if (i + 2 < n && source[i + 2] === "'") { i += 3; continue; }
      i++; continue;
    }
    if (/[A-Za-z_]/.test(c)) {
      let j = i + 1; while (j < n && /[A-Za-z0-9_]/.test(source[j])) j++;
      tokens.push({ type: "ident", value: source.slice(i, j), line });
      i = j; continue;
    }
    if ("{}()[]#".includes(c)) { tokens.push({ type: "punct", value: c, line }); i++; continue; }
    tokens.push({ type: "other", value: c, line });
    i++;
  }
  return tokens;
}
