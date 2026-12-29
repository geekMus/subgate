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

console.log("test-url-scheme: all assertions passed");
