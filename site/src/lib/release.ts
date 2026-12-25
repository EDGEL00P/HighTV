// Live release metadata from the public GitHub Releases API (unauthenticated,
// CORS-enabled). The release panel is fully server-rendered with the current
// version; this only refreshes numbers and asset links when the API answers.

export const REPO = "EDGEL00P/HighTV";
export const REPO_URL = `https://github.com/${REPO}`;
export const RELEASES_URL = `${REPO_URL}/releases`;
export const LATEST_RELEASE_URL = `${REPO_URL}/releases/latest`;

export type ReleaseAsset = {
  name: string;
  size: number;
  url: string;
  digest: string | null;
};

export type ReleaseInfo = {
  version: string;
  tag: string;
  publishedAt: string;
  htmlUrl: string;
  assets: ReleaseAsset[];
};

type GitHubAsset = {
  name?: string;
  size?: number;
  browser_download_url?: string;
  digest?: string | null;
};

type GitHubRelease = {
  tag_name?: string;
  name?: string;
  published_at?: string;
  html_url?: string;
  assets?: GitHubAsset[];
};

export async function fetchLatestRelease(signal?: AbortSignal): Promise<ReleaseInfo | null> {
  try {
    const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
      signal,
    });
    if (!res.ok) return null;
    const data = (await res.json()) as GitHubRelease;
    if (!data.tag_name) return null;
    return {
      version: data.tag_name,
      tag: data.tag_name,
      publishedAt: data.published_at ?? "",
      htmlUrl: data.html_url ?? LATEST_RELEASE_URL,
      assets: (data.assets ?? [])
        .filter((a) => a.name && a.browser_download_url)
        .map((a) => ({
          name: a.name as string,
          size: a.size ?? 0,
          url: a.browser_download_url as string,
          digest: a.digest ?? null,
        })),
    };
  } catch {
    return null;
  }
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "—";
  const mb = bytes / 1_000_000;
  return `${mb.toFixed(2)} MB`;
}

export function formatDate(iso: string): string {
  if (!iso) return "—";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "—";
  return new Intl.DateTimeFormat("en", { dateStyle: "medium", timeZone: "UTC" }).format(date);
}

export function sha256FromDigest(digest: string | null): string {
  if (!digest) return "—";
  const [scheme, value] = digest.split(":", 2);
  return scheme === "sha256" && value ? value : digest;
}