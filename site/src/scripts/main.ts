import {
  fetchLatestRelease,
  formatBytes,
  formatDate,
  sha256FromDigest,
  type ReleaseInfo,
} from "../lib/release";

/* --------------------------------------------------------------------------
   Theme toggle (initial theme is applied inline in <head> to avoid a flash)
   -------------------------------------------------------------------------- */
const root = document.documentElement;
const themeToggle = document.querySelector<HTMLButtonElement>("[data-theme-toggle]");

function syncThemeButton(): void {
  if (!themeToggle) return;
  const isLight = root.dataset.theme === "light";
  themeToggle.setAttribute("aria-label", isLight ? "Switch to dark theme" : "Switch to light theme");
  themeToggle.setAttribute("aria-pressed", String(isLight));
}

themeToggle?.addEventListener("click", () => {
  const next = root.dataset.theme === "light" ? "dark" : "light";
  root.dataset.theme = next;
  try {
    localStorage.setItem("hightv-theme", next);
  } catch {
    /* storage disabled: theme still switches for this page view */
  }
  syncThemeButton();
});
syncThemeButton();

/* --------------------------------------------------------------------------
   Header scrolled state
   -------------------------------------------------------------------------- */
const header = document.querySelector<HTMLElement>(".site-header");
let scrollTicking = false;
function syncHeader(): void {
  header?.classList.toggle("is-scrolled", window.scrollY > 8);
  scrollTicking = false;
}
window.addEventListener(
  "scroll",
  () => {
    if (!scrollTicking) {
      scrollTicking = true;
      requestAnimationFrame(syncHeader);
    }
  },
  { passive: true },
);
syncHeader();

/* --------------------------------------------------------------------------
   Mobile navigation (native <dialog>)
   -------------------------------------------------------------------------- */
const mobileMenu = document.querySelector<HTMLDialogElement>("#mobile-menu");
document.querySelector("[data-menu-open]")?.addEventListener("click", () => {
  if (mobileMenu && !mobileMenu.open) mobileMenu.showModal();
});
document.querySelectorAll("[data-menu-close]").forEach((el) => {
  el.addEventListener("click", () => mobileMenu?.close());
});
mobileMenu?.addEventListener("click", (event) => {
  if (event.target === mobileMenu) mobileMenu.close();
});
mobileMenu?.querySelectorAll("a").forEach((link) => {
  link.addEventListener("click", () => mobileMenu.close());
});

/* --------------------------------------------------------------------------
   Copy buttons: <button data-copy="text"> or data-copy-target="selector"
   -------------------------------------------------------------------------- */
async function writeClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* fall through to legacy path */
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  let ok = false;
  try {
    ok = document.execCommand("copy");
  } catch {
    ok = false;
  }
  area.remove();
  return ok;
}

document.querySelectorAll<HTMLButtonElement>("[data-copy], [data-copy-target]").forEach((button) => {
  const label = button.querySelector<HTMLElement>(".copy-label");
  const defaultLabel = label?.textContent ?? "Copy";
  let timer = 0;
  button.addEventListener("click", async () => {
    let text = button.dataset.copy ?? "";
    const targetSelector = button.dataset.copyTarget;
    if (!text && targetSelector) {
      const target = document.querySelector(targetSelector);
      text = target?.getAttribute("title")?.trim() || target?.textContent?.trim() || "";
    }
    if (!text) return;
    const ok = await writeClipboard(text);
    button.classList.toggle("is-copied", ok);
    if (label) label.textContent = ok ? "Copied" : "Copy failed";
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      button.classList.remove("is-copied");
      if (label) label.textContent = defaultLabel;
    }, 1600);
  });
});

/* --------------------------------------------------------------------------
   Release panel: live metadata from the GitHub Releases API
   -------------------------------------------------------------------------- */
const releasePanels = document.querySelectorAll<HTMLElement>("[data-release-panel]");
if (releasePanels.length > 0) {
  void hydrateRelease(releasePanels);
}

async function hydrateRelease(panels: NodeListOf<HTMLElement>): Promise<void> {
  const release: ReleaseInfo | null = await fetchLatestRelease();
  if (!release) return;
  const asset = (name: string) => release.assets.find((a) => a.name === name);
  const apk = asset("hightv_app.apk");
  const source = asset(`hightv-source-${release.tag}.tar.gz`) ?? release.assets.find((a) => a.name.startsWith("hightv-source-"));
  const update = asset("update.json");
  const sums = asset("SHA256SUMS");
  const sha = sha256FromDigest(apk?.digest ?? null);

  panels.forEach((panel) => {
    const set = (key: string, value: string) => {
      const el = panel.querySelector<HTMLElement>(`[data-release="${key}"]`);
      if (el && value && value !== "—") el.textContent = value;
    };
    set("version", release.version);
    set("date", formatDate(release.publishedAt));
    if (apk?.size) set("size", formatBytes(apk.size));
    const fullSha = sha !== "—" ? sha : null;
    if (fullSha) {
      panel.querySelectorAll<HTMLElement>("[data-release='sha']").forEach((el) => {
        el.textContent = fullSha.length > 16 ? `${fullSha.slice(0, 10)}…${fullSha.slice(-6)}` : fullSha;
        el.title = fullSha;
      });
    }

    const links: Record<string, string | undefined> = {
      apk: apk?.url,
      source: source?.url,
      update: update?.url,
      sums: sums?.url,
      release: release.htmlUrl,
    };
    Object.entries(links).forEach(([key, url]) => {
      if (!url) return;
      panel.querySelectorAll<HTMLAnchorElement>(`[data-release-link="${key}"]`).forEach((a) => {
        a.href = url;
      });
    });
    const versionLabels = panel.querySelectorAll<HTMLElement>("[data-release-version-label]");
    versionLabels.forEach((el) => {
      el.textContent = release.version;
    });
    panel.dataset.releaseLive = "true";
  });
}

/* --------------------------------------------------------------------------
   Home preview: roving dock focus driven by arrows, Home/End and pointer
   -------------------------------------------------------------------------- */
const demos = document.querySelectorAll<HTMLElement>("[data-tv-demo]");
demos.forEach((demo) => {
  const items = Array.from(demo.querySelectorAll<HTMLButtonElement>(".tv-dock-item"));
  const label = demo.querySelector<HTMLElement>(".tv-dock-label");
  const clock = demo.querySelector<HTMLElement>("[data-tv-clock]");
  const greeting = demo.querySelector<HTMLElement>("[data-tv-greeting]");
  const dateline = demo.querySelector<HTMLElement>("[data-tv-date]");
  if (items.length === 0) return;

  let index = 0;
  function select(next: number, focus = false): void {
    index = (next + items.length) % items.length;
    items.forEach((item, i) => {
      item.classList.toggle("is-focused", i === index);
      item.tabIndex = i === index ? 0 : -1;
      item.setAttribute("aria-pressed", String(i === index));
    });
    const active = items[index];
    if (label) {
      label.textContent = active.dataset.label ?? active.getAttribute("aria-label") ?? "";
      const center = active.offsetLeft + active.offsetWidth / 2;
      label.style.setProperty("--label-x", `${center}px`);
    }
    if (focus) active.focus();
  }

  items.forEach((item, i) => {
    item.addEventListener("click", () => select(i));
    item.addEventListener("focus", () => select(i));
  });
  demo.addEventListener("keydown", (event) => {
    const key = event.key;
    if (key === "ArrowRight") {
      event.preventDefault();
      select(index + 1, true);
    } else if (key === "ArrowLeft") {
      event.preventDefault();
      select(index - 1, true);
    } else if (key === "Home") {
      event.preventDefault();
      select(0, true);
    } else if (key === "End") {
      event.preventDefault();
      select(items.length - 1, true);
    }
  });
  select(0);

  // Live clock, greeting and date for the preview (device-local time).
  const tick = () => {
    const now = new Date();
    const hour = now.getHours();
    if (greeting) {
      greeting.textContent =
        hour < 5
          ? "Good night"
          : hour < 12
            ? "Good morning"
            : hour < 17
              ? "Good afternoon"
              : hour < 22
                ? "Good evening"
                : "Good night";
    }
    if (clock) {
      const h = String(hour % 12 || 12).padStart(2, "0");
      const m = String(now.getMinutes()).padStart(2, "0");
      clock.textContent = `${h}:${m}`;
    }
    if (dateline) {
      dateline.textContent = new Intl.DateTimeFormat("en", {
        weekday: "short",
        day: "numeric",
        month: "short",
      }).format(now);
    }
  };
  tick();
  window.setInterval(tick, 15_000);
});