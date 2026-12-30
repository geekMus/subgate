import { t } from "@shared/i18n";
import { exchangeReasonKey } from "./backendExchange";

/** Show only known, actionable diagnostics. Never render raw responses or backend errors. */
export function exchangeReasonLabel(reason?: string): string {
  switch (exchangeReasonKey(reason)) {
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
