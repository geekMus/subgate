import { t } from "@shared/i18n";
import type { RemoteConfigItem } from "@shared/types";
import { internalRuleId, normalizeHexColor, REMOTE_CONFIG_MAX_TAGS, REMOTE_CONFIG_TAG_TEXT_MAX } from "@shared/remoteConfig";

export interface RemoteConfigEntry {
  item: RemoteConfigItem;
  index: number;
}

export function validateGroupName(raw: string): string {
  const group = raw.trim();
  if (!group) return t("remoteConfig.enterGroupName");
  if ([...group].length > 40) return t("remoteConfig.groupNameCannotExceed40Characters");
  if (/[\u0000-\u001f\u007f]/.test(group)) return t("remoteConfig.groupNameCannotContainControlCharacters");
  return "";
}

function isValidHttpUrl(url: string): boolean {
  try {
    const parsed = new URL(url);
    return ["http:", "https:"].includes(parsed.protocol) && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

export function remoteItemError(item: RemoteConfigItem): string {
  const group = item.group.trim();
  const label = item.label.trim();
  const url = item.url.trim();
  const groupError = validateGroupName(group);
  if (groupError) return groupError;
  if (!label) return t("remoteConfig.enterRuleConfigName");
  if ([...label].length > 200) return t("remoteConfig.ruleConfigNameCannotExceed200");
  if (/[\u0000-\u001f\u007f]/.test(label)) return t("remoteConfig.ruleConfigNameCannotContainControl");
  if (!url) return t("remoteConfig.enterRuleUrl");
  if (url.length > 1024) return t("remoteConfig.ruleUrlCannotExceed1024Characters");
  if (/\s/.test(url)) return t("remoteConfig.ruleUrlCannotContainSpaces");
  const isManaged = Boolean(item.builtinId || item.dynamicRuleId);
  const isRelativeProjectRule = /^\/__sg\/rules\/[A-Za-z0-9._-]+\.ini$/i.test(url);
  if (isManaged) {
    if (!internalRuleId(url) && !isValidHttpUrl(url)) {
      return t("remoteConfig.ruleUrlMustValidHttpLink");
    }
  } else if (isRelativeProjectRule) {
    // 项目预设规则统一以相对路径 `/__sg/rules/<id>.ini` 保存
  } else if (internalRuleId(url)) {
    return t("remoteConfig.managedImportForbidden");
  } else if (!isValidHttpUrl(url)) {
    return t("remoteConfig.ruleUrlMustValidHttpLink");
  }
  const tags = item.tags ?? [];
  if (tags.length > REMOTE_CONFIG_MAX_TAGS) {
    return t("remoteConfig.upCountTags", { count: REMOTE_CONFIG_MAX_TAGS });
  }
  const seen = new Set<string>();
  for (const tag of tags) {
    const text = tag.text.trim();
    if (!text) return t("remoteConfig.tagTextCannotEmpty");
    if ([...text].length > REMOTE_CONFIG_TAG_TEXT_MAX) {
      return t("remoteConfig.tagTextCannotExceedCountCharacters", { count: REMOTE_CONFIG_TAG_TEXT_MAX });
    }
    if (/[\u0000-\u001f\u007f]/.test(text)) return t("remoteConfig.tagTextCannotContainControlCharacters");
    if (!normalizeHexColor(tag.color)) return t("remoteConfig.tagColorMustRrggbbFormat");
    if (seen.has(text)) return t("remoteConfig.duplicateTagText", { text });
    seen.add(text);
  }
  return "";
}
