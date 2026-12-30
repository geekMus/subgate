import { t } from "@shared/i18n";

export interface AlertEventGroup {
  title: string;
  items: readonly string[];
}

/** 通知页展示的触发事件概览；新增告警事件时同步维护。 */
export function alertEventGroups(): AlertEventGroup[] {
  return [
    {
      title: t("admin.backends"),
      items: [t("alerts.backendAutoPaused"), t("alerts.connectionCheckFailureRecovery"), t("alerts.resumedAcceptingRequests"), t("alerts.allBackendsUnavailable")],
    },
  ];
}
