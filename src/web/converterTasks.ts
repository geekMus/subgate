import { t } from "@shared/i18n";
import type { ConverterTaskSummary } from "@shared/types";

export function converterStatusMeta(status: string): { label: string; className: string } {
  switch (status) {
    case "running": return { label: t("admin.running"), className: "st-pill--ok" };
    case "stopped": return { label: t("admin.stopped"), className: "" };
    case "creating": return { label: t("converters.creating"), className: "st-pill--warn" };
    case "error": return { label: t("admin.error"), className: "st-pill--danger" };
    default: return { label: status || t("common.unknown"), className: "" };
  }
}

export function converterTaskActionLabel(action: string): string {
  switch (action) {
    case "install":
      return t("admin.installConverter");
    case "uninstall":
      return t("admin.uninstallConverter");
    case "start":
      return t("converters.startInstance");
    case "stop":
      return t("converters.stopInstance");
    case "restart":
      return t("converters.restartInstance");
    case "check-update":
      return t("admin.checkUpdates");
    case "update":
      return t("converters.updateInstance");
    case "rollback":
      return t("converters.rollbackInstance");
    case "configure":
      return t("converters.modifyContainerConfiguration");
    case "auto-update":
      return t("converters.autoUpdateScan");
    default:
      return action;
  }
}

export function isConverterTaskActive(
  task?: Pick<ConverterTaskSummary, "status"> | null,
): boolean {
  return task?.status === "queued" || task?.status === "running";
}

export function converterTaskStatusLabel(status: string): string {
  if (status === "queued") return t("converters.queued");
  if (status === "running") return t("converters.running");
  if (status === "success") return t("converters.completed");
  if (status === "error") return t("admin.failed");
  return status;
}

export function converterTaskStatusClass(status: string): string {
  if (status === "queued") return "is-queued";
  if (status === "running") return "is-running";
  if (status === "success") return "is-success";
  if (status === "error") return "is-error";
  return "";
}

export function formatTaskDuration(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  if (total < 60) return t("converters.secondsSec", { seconds: total });
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  if (minutes < 60) return t("admin.duration", { minutes, seconds });
  return t("converters.hoursHMinutesMin", {
    hours: Math.floor(minutes / 60),
    minutes: minutes % 60,
  });
}
