export interface AggUrlParts {
  origin: string;
  prefix: string;
  token: string;
  query: string;
}

/**
 * Splits an aggregation subscription URL (absolute or relative) into
 * semantic segments around `/agg/<token>` so the UI can emphasize the
 * subscription ID without breaking native copy / select-all behavior.
 */
export function splitAggSubscriptionUrl(raw: string): AggUrlParts | null {
  const value = raw.trim();
  if (!value) return null;
  const marker = "/agg/";
  const idx = value.indexOf(marker);
  if (idx === -1) return null;
  const origin = value.slice(0, idx);
  const after = value.slice(idx + marker.length);
  const queryIdx = after.search(/[?#]/);
  const token = queryIdx === -1 ? after : after.slice(0, queryIdx);
  if (!token) return null;
  const query = queryIdx === -1 ? "" : after.slice(queryIdx);
  return { origin, prefix: marker, token, query };
}
