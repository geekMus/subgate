export type ReleaseGroupKey =
  | "breaking"
  | "feature"
  | "perf"
  | "fix"
  | "improvement"
  | "other";

export type ReleaseAreaKey =
  | "aggregation"
  | "rules"
  | "backends"
  | "public"
  | "security"
  | "network"
  | "ops"
  | "ui"
  | "other";

export const RELEASE_GROUP_ORDER: readonly ReleaseGroupKey[] = [
  "breaking",
  "feature",
  "perf",
  "fix",
  "improvement",
  "other",
];

export const RELEASE_AREA_ORDER: readonly ReleaseAreaKey[] = [
  "aggregation",
  "rules",
  "backends",
  "public",
  "security",
  "network",
  "ops",
  "ui",
  "other",
];

/** 归一化后的分组标题别名表（中英文），置于 src/web/i18n/ 供解析器确定性归类。 */
export const RELEASE_GROUP_ALIASES: Record<Exclude<ReleaseGroupKey, "other">, readonly string[]> = {
  breaking: [
    "重要与破坏性变更",
    "破坏性变更",
    "重大变更",
    "breaking changes",
    "breaking change",
    "breaking",
  ],
  feature: [
    "新功能",
    "新增功能",
    "features",
    "new features",
    "feature",
    "highlights",
  ],
  perf: [
    "性能改进",
    "性能优化",
    "performance improvements",
    "performance",
    "perf",
  ],
  fix: [
    "问题修复",
    "错误修复",
    "bug 修复",
    "bug fixes",
    "bug fix",
    "fixes",
    "fix",
  ],
  improvement: [
    "优化与改进",
    "改进",
    "优化",
    "维护与重构",
    "improvements",
    "improvement",
    "changes",
    "refactor",
  ],
};

/** 归一化后的模块标题别名表（中英文），顺序与 scripts/generate-release-notes.ts 对齐。 */
export const RELEASE_AREA_ALIASES: Record<Exclude<ReleaseAreaKey, "other">, readonly string[]> = {
  aggregation: [
    "订阅与聚合",
    "subscriptions & aggregation",
    "subscriptions and aggregation",
    "aggregation",
    "subscriptions",
  ],
  rules: [
    "规则管理",
    "rule management",
    "rules",
  ],
  backends: [
    "后端池与交换",
    "backends & exchange",
    "backends and exchange",
    "backends",
    "exchange",
    "routing",
  ],
  public: [
    "公开服务与短链",
    "public service & short links",
    "public service and short links",
    "public",
    "short links",
  ],
  security: [
    "安全防护与脱敏",
    "security & masking",
    "security and masking",
    "security",
    "masking",
  ],
  network: [
    "网络与代理",
    "network & proxy",
    "network and proxy",
    "network",
    "proxy",
  ],
  ops: [
    "更新与运维",
    "updates & operations",
    "updates and operations",
    "operations",
    "updates",
    "settings",
  ],
  ui: [
    "界面与交互",
    "interface & ux",
    "interface and ux",
    "interface",
    "ui",
  ],
};
