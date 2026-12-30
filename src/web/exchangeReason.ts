import { t } from "@shared/i18n";
import { exchangeReasonKey } from "./backendExchange";

/** Show only known, actionable diagnostics. Never render raw responses or backend errors. */
export function exchangeReasonLabel(reason?: string): string {
  switch (exchangeReasonKey(reason)) {
    case "exchange.checkSelfReference":
      return t("exchange.checkSelfReference");
    case "exchange.checkCascadeLoop":
      return t("exchange.checkCascadeLoop");
    case "exchange.checkCascadeDepth":
      return t("exchange.checkCascadeDepth");
    case "exchange.checkNoExecutor":
      return t("exchange.checkNoExecutor");
    case "exchange.checkCapabilityResponse":
      return t("exchange.checkCapabilityResponse");
    case "exchange.checkNativeProtocol":
      return t("exchange.checkNativeProtocol");
    case "exchange.checkCapacity":
      return t("exchange.checkCapacity");
    case "exchange.checkTargets":
      return t("exchange.checkTargets");
    case "exchange.checkCredential":
      return t("exchange.checkCredential");
    case "exchange.checkCallback":
      return t("exchange.checkCallback");
    case "backends.connectionTimedOut":
      return t("backends.connectionTimedOut");
    case "backends.connectionFailedNoResponseBackend":
      return t("backends.connectionFailedNoResponseBackend");
    case "exchange.checkCapability":
      return t("exchange.checkCapability");
    case "exchange.remoteDisabled":
      return t("exchange.remoteDisabled");
    case "exchange.checkSettings":
      return t("exchange.checkSettings");
    default:
      return "";
  }
}

/** Reachability is independent of the exchange handshake. */
export function exchangeFailureTitle(item?: { reason: string; transport: string } | null): string {
  if (!item?.reason || item.reason === "ok" || item.transport !== "native_push") return "";
  switch (item.reason) {
    case "backend_self_reference": return t("exchange.badgeSelf");
    case "cascade_loop": return t("exchange.badgeLoop");
    case "cascade_depth_exceeded": return t("exchange.badgeDepth");
    case "backend_no_executor": return t("exchange.badgeNotReady");
    default: return t("exchange.badgeFailed");
  }
}
