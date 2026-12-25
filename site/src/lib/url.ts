// GitHub Pages project site base: "/HighTV/". Every in-site link and public
// asset goes through href() so the build works under the /HighTV/ prefix.
export const BASE = import.meta.env.BASE_URL;

export function href(path = ""): string {
  if (/^(https?:|mailto:|tel:|#)/.test(path)) return path;
  return BASE + path.replace(/^\/+/, "");
}

export function isCurrentPage(pathname: string, target: string): boolean {
  const current = pathname.startsWith(BASE)
    ? pathname.slice(BASE.length)
    : pathname.replace(/^\/+/, "");
  const clean = current.replace(/\/+$/, "");
  if (target === "") return clean === "";
  return clean === target || clean.startsWith(`${target}/`);
}