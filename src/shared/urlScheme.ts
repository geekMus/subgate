/**
 * Shared public URL and scheme normalization helpers.
 * Ensures links stay consistent with the configured `publicBaseUrl` (preserving
 * `https://` when configured) and never silently default bare domains or
 * same-host inputs to `http://`.
 */

const SCHEME_PREFIX_RE = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//;
const BARE_HOST_SEGMENT_RE =
  /^(?:localhost(?::\d{1,5})?|(?:[a-zA-Z0-9-]+\.)+[a-zA-Z0-9-]+(?::\d{1,5})?|(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?)$/;

function defaultBrowserOrigin(): string {
  return typeof window !== "undefined" && window.location?.origin ? window.location.origin : "";
}

/** Trim whitespace and trailing slashes from a configured base URL. */
export function normalizeBaseUrl(raw?: string | null): string {
  return (raw ?? "").trim().replace(/\/+$/, "");
}

function localHost(host: string): boolean {
  return /^(?:localhost\.?|127(?:\.\d+){3}|0\.0\.0\.0|\[::1?\])$/i.test(host);
}

/** Use the browser host for local defaults, never the admin/Vite port. */
export function resolvePublicBaseUrl(
  configuredBaseUrl?: string | null,
  fallbackOrigin: string = defaultBrowserOrigin(),
): string {
  return resolveLinkOrigin([configuredBaseUrl], fallbackOrigin);
}

export function resolveLinkOrigin(
  candidates: (string | null | undefined)[],
  browserOrigin = defaultBrowserOrigin(),
  publicPort?: number,
): string {
  const browser = parseHttpUrl(browserOrigin);
  let local: URL | undefined;
  for (const raw of candidates) {
    const url = parseHttpUrl(normalizeBaseUrl(raw));
    if (!url || url.username || url.password || url.search || url.hash || url.pathname !== "/") continue;
    if (!localHost(url.hostname)) return url.origin;
    local ??= url;
  }
  if (!browser) return local?.origin ?? "";
  if (publicPort !== undefined) {
    // Older admin servers do not expose the listener port in a header.
    browser.port = Number.isInteger(publicPort) && publicPort > 0 && publicPort <= 65535
      ? String(publicPort) : local?.port || "27100";
  } else if (local && local.hostname === browser.hostname && local.protocol === browser.protocol) {
    return local.origin;
  }
  return browser.origin;
}

/** Keep internal rules portable without rewriting a source URL or third-party rule. */
export function portableRuleUrl(raw: string): string {
  const url = parseHttpUrl(raw);
  if (!url || !localHost(url.hostname) || !/^\/__sg\/rules\/[\w.-]+\.ini$/i.test(url.pathname)) return raw;
  return `${url.pathname}${url.search}${url.hash}`;
}

/**
 * Join a relative path (e.g. `/agg/...`, `/d/...`, `/sub?...`) onto the resolved
 * public base URL. Preserves already-absolute `http(s)://` URLs verbatim.
 */
export function buildAbsolutePublicUrl(
  path: string,
  configuredBaseUrl?: string | null,
  fallbackOrigin: string = defaultBrowserOrigin(),
): string {
  const trimmedPath = path.trim();
  if (!trimmedPath) return "";
  if (/^https?:\/\//i.test(trimmedPath)) return trimmedPath;
  const base = resolvePublicBaseUrl(configuredBaseUrl, fallbackOrigin);
  if (!base) return trimmedPath;
  // Preserve the exact encoding of subscription sources, signatures and other parameters.
  const pathWithRule = trimmedPath.replace(/([?&]config=)([^&#]*)/gi, (pair, prefix, encoded) => {
    try {
      const raw = decodeURIComponent(encoded);
      const rule = portableRuleUrl(raw);
      return rule === raw ? pair : prefix + encodeURIComponent(rule);
    } catch {
      return pair;
    }
  });
  return `${base}${pathWithRule.startsWith("/") ? pathWithRule : `/${pathWithRule}`}`;
}

function parseHttpUrl(raw: string): URL | null {
  if (!raw) return null;
  try {
    const parsed = new URL(raw);
    return parsed.protocol === "http:" || parsed.protocol === "https:" ? parsed : null;
  } catch {
    return null;
  }
}

/**
 * Normalize a single user-entered subscription/source URL:
 * - Bare domain without scheme (e.g. `sub.example.com/agg/xyz`) -> prepends
 *   the scheme of `preferredBaseUrl` (or current page origin, defaulting to `https:`).
 * - Protocol-relative (`//sub.example.com/...`) -> prepends the preferred scheme.
 * - Root-relative path (`/agg/xyz`) -> prepends the resolved base URL when available.
 * - `http://` targeting the same host as an `https://` `preferredBaseUrl` (or HTTPS
 *   page origin) -> upgrades to `https://` so forced-HTTPS gateways do not 403/502.
 * - Non-HTTP node URIs (`vmess://`, `vless://`, `ss://`, etc.) and third-party
 *   `http://` URLs are preserved untouched.
 */
export function normalizeUserInputUrl(
  raw: string,
  preferredBaseUrl?: string | null,
  fallbackOrigin: string = defaultBrowserOrigin(),
): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";

  const base = resolvePublicBaseUrl(preferredBaseUrl, fallbackOrigin);
  const baseParsed = parseHttpUrl(base);
  const preferredProtocol = baseParsed?.protocol ?? "https:";

  if (trimmed.startsWith("//")) {
    return `${preferredProtocol}${trimmed}`;
  }

  if (trimmed.startsWith("/")) {
    return base ? `${base}${trimmed}` : trimmed;
  }

  if (SCHEME_PREFIX_RE.test(trimmed)) {
    if (/^http:\/\//i.test(trimmed) && baseParsed?.protocol === "https:") {
      try {
        const parsed = new URL(trimmed);
        if (parsed.host.toLowerCase() === baseParsed.host.toLowerCase()) {
          parsed.protocol = "https:";
          return parsed.toString();
        }
      } catch {
        // Keep malformed URL untouched for downstream validation.
      }
    }
    return trimmed;
  }

  // Only add a scheme when the input looks like a bare host[/path] without whitespace.
  if (!/\s/.test(trimmed)) {
    const hostPart = trimmed.split(/[/?#]/, 1)[0] ?? "";
    if (BARE_HOST_SEGMENT_RE.test(hostPart)) {
      return `${preferredProtocol}//${trimmed}`;
    }
  }

  return trimmed;
}

/**
 * Split multi-line or `|`-delimited source URLs and normalize each entry with
 * `normalizeUserInputUrl`.
 */
export function normalizeSourceUrls(
  raw: string,
  preferredBaseUrl?: string | null,
  fallbackOrigin: string = defaultBrowserOrigin(),
): string {
  return raw
    .split(/\r?\n/)
    .flatMap((line) => line.split("|"))
    .map((part) => normalizeUserInputUrl(part, preferredBaseUrl, fallbackOrigin))
    .filter(Boolean)
    .join("|");
}
