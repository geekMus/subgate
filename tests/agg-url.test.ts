import { describe, expect, test } from "bun:test";
import { splitAggSubscriptionUrl } from "../src/web/utils/aggUrl";

describe("splitAggSubscriptionUrl", () => {
  test("splits absolute url with query string", () => {
    expect(
      splitAggSubscriptionUrl("https://sub.example.com/agg/abc123def456?target=clash&config=foo"),
    ).toEqual({
      origin: "https://sub.example.com",
      prefix: "/agg/",
      token: "abc123def456",
      query: "?target=clash&config=foo",
    });
  });

  test("splits absolute url without query string", () => {
    expect(splitAggSubscriptionUrl("https://sub.example.com/agg/daily-main")).toEqual({
      origin: "https://sub.example.com",
      prefix: "/agg/",
      token: "daily-main",
      query: "",
    });
  });

  test("splits relative path", () => {
    expect(splitAggSubscriptionUrl("/agg/my-id#note")).toEqual({
      origin: "",
      prefix: "/agg/",
      token: "my-id",
      query: "#note",
    });
  });

  test("returns null for non-agg url or empty token", () => {
    expect(splitAggSubscriptionUrl("")).toBeNull();
    expect(splitAggSubscriptionUrl("https://sub.example.com/d/abc123")).toBeNull();
    expect(splitAggSubscriptionUrl("https://sub.example.com/agg/")).toBeNull();
    expect(splitAggSubscriptionUrl("https://sub.example.com/agg/?target=clash")).toBeNull();
  });
});
