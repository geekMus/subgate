/**
 * GitHub 头像统一走后端代理：后台页面 CSP 只允许同源图片（img-src 'self' data:），
 * 部分网络下浏览器也无法直连 avatars.githubusercontent.com；代理失败时回退为登录名首字母。
 */
export function starAvatarSrc(login?: string | null, avatarUrl?: string | null): string {
  if (!avatarUrl?.trim()) return "";
  // v 参数让换账号后重新取图，避免浏览器命中上一个账号的头像缓存。
  return `/api/admin/star/avatar?v=${encodeURIComponent(login?.trim() || "self")}`;
}

/** 头像加载失败（后端同样取不到）时改为首字母占位，避免出现破图图标。 */
export function onStarAvatarError(event: Event, login?: string | null): void {
  const img = event.target;
  if (!(img instanceof HTMLImageElement) || img.dataset.starAvatarFallback === "letter") return;
  img.dataset.starAvatarFallback = "letter";
  img.src = letterAvatar(login);
}

function letterAvatar(login?: string | null): string {
  const initial = (login?.trim().charAt(0) || "@").toUpperCase();
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64"><rect width="64" height="64" rx="32" fill="#e5e7eb"/><text x="32" y="43" text-anchor="middle" font-family="ui-sans-serif,-apple-system,'Segoe UI',sans-serif" font-size="30" font-weight="600" fill="#475569">${escapeXml(initial)}</text></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function escapeXml(value: string): string {
  return value.replace(/[&<>"']/g, (ch) => {
    switch (ch) {
      case "&":
        return "&amp;";
      case "<":
        return "&lt;";
      case ">":
        return "&gt;";
      case '"':
        return "&quot;";
      default:
        return "&apos;";
    }
  });
}
