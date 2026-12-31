import assert from "node:assert/strict";
import {
  buildAbsolutePublicUrl,
  normalizeSourceUrls,
  normalizeUserInputUrl,
  resolvePublicBaseUrl,
} from "../src/shared/urlScheme";

// 1. resolvePublicBaseUrl prefers configured publicBaseUrl (preserving https://) and falls back to origin
assert.equal(
  resolvePublicBaseUrl("https://sub.geekmus.com/", "http://127.0.0.1:27100"),
  "https://sub.geekmus.com",
);
assert.equal(
  resolvePublicBaseUrl("", "https://sub.geekmus.com/"),
  "https://sub.geekmus.com",
);

// 2. buildAbsolutePublicUrl joins paths without hardcoding http://
assert.equal(
  buildAbsolutePublicUrl("/agg/abc123", "https://sub.geekmus.com/", "http://127.0.0.1:27100"),
  "https://sub.geekmus.com/agg/abc123",
);
assert.equal(
  buildAbsolutePublicUrl("/d/xyz", "", "https://sub.geekmus.com"),
  "https://sub.geekmus.com/d/xyz",
);

// 3. Bare domain without scheme adopts preferred https:// protocol (never defaults to http://)
assert.equal(
  normalizeUserInputUrl("sub.geekmus.com/agg/sjw4hs8un9gxfgm3a6beczys", "https://sub.geekmus.com"),
  "https://sub.geekmus.com/agg/sjw4hs8un9gxfgm3a6beczys",
);
assert.equal(
  normalizeUserInputUrl("example.com/sub?a=1", "", "https://sub.geekmus.com"),
  "https://example.com/sub?a=1",
);
assert.equal(
  normalizeUserInputUrl("example.com/sub", "", ""),
  "https://example.com/sub",
);

// 4. Same-host http:// upgrades to https:// when publicBaseUrl is https://
assert.equal(
  normalizeUserInputUrl(
    "http://sub.geekmus.com/agg/sjw4hs8un9gxfgm3a6beczys",
    "https://sub.geekmus.com",
  ),
  "https://sub.geekmus.com/agg/sjw4hs8un9gxfgm3a6beczys",
);

// 5. Third-party http:// and proxy node URIs remain untouched
assert.equal(
  normalizeUserInputUrl("http://other-upstream.example:8080/sub", "https://sub.geekmus.com"),
  "http://other-upstream.example:8080/sub",
);
assert.equal(
  normalizeUserInputUrl("vless://uuid@example.com:443?type=ws#node1", "https://sub.geekmus.com"),
  "vless://uuid@example.com:443?type=ws#node1",
);

// 6. Multi-line / pipe-separated source URLs normalize every entry consistently
const normalizedMulti = normalizeSourceUrls(
  ["sub.geekmus.com/agg/aaa", "http://sub.geekmus.com/agg/bbb", "/agg/ccc"].join("\n"),
  "https://sub.geekmus.com",
);
assert.equal(
  normalizedMulti,
  "https://sub.geekmus.com/agg/aaa|https://sub.geekmus.com/agg/bbb|https://sub.geekmus.com/agg/ccc",
);

// 7. Inline pipe-separated values normalize each segment
assert.equal(
  normalizeSourceUrls("sub.geekmus.com/a|http://sub.geekmus.com/b", "https://sub.geekmus.com"),
  "https://sub.geekmus.com/a|https://sub.geekmus.com/b",
);

// The browser, not a proxied Host header, knows which machine the user visited.
const admin = "http://192.0.2.10:27102";
const expected = "http://192.0.2.10:27100";
for (const base of ["http://127.0.0.1:8080", "http://localhost:27101", "http://[::1]:8080", "https://custom.example:444"]) {
  assert.equal(resolvePublicBaseUrl(` ${base}/ `, admin, 27100), base);
  assert.equal(buildAbsolutePublicUrl("/agg/demo", base, admin), `${base}/agg/demo`);
  assert.equal(buildAbsolutePublicUrl("/d/demo", base, admin), `${base}/d/demo`);
  const rule = `${base}/__sg/rules/default.ini`;
  const path = `/sub?url=https%3A%2F%2Fexample.org&config=${encodeURIComponent(rule)}`;
  assert.equal(buildAbsolutePublicUrl(path, base, admin), `${base}${path}`);
}
for (const base of ["", "  ", null, undefined]) {
  assert.equal(resolvePublicBaseUrl(base, admin, 27100), expected);
  assert.equal(resolvePublicBaseUrl(base, "http://[2001:db8::1]:27101", 8123), "http://[2001:db8::1]:8123");
  assert.equal(resolvePublicBaseUrl(base, "https://portal.example:8443"), "https://portal.example:8443");
  assert.equal(resolvePublicBaseUrl(base, "http://localhost:27102", 27100), "http://localhost:27100");
}
assert.equal(resolvePublicBaseUrl("", admin, 0), "");
assert.equal(resolvePublicBaseUrl("", admin, 65536), "");

console.log("test-url-scheme: all assertions passed");
