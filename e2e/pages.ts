// Shared page list for visual.spec.ts and a11y.spec.ts (.plans/038 P0-3).
//
// The authed pages need the worker in DEV_MODE with the fixture loaded
// (e2e/fixtures/seed.sql + POST /api/events/reseed-kv); CI's e2e job does
// both. Override the fixture ids with E2E_* env vars to point at other data.
import type { BrowserContext, Page } from "@playwright/test";

export const EVENT_ID = process.env.E2E_EVENT_ID ?? "e2e-event";
export const EVENT_SLUG = process.env.E2E_EVENT_SLUG ?? "e2e-builders-night";
export const ATTENDEE_ID = process.env.E2E_ATTENDEE_ID ?? "e2e-att-01";
export const EVENT_NAME = process.env.E2E_EVENT_NAME ?? "E2E Builders Night";
export const CLAIM_TOKEN = process.env.E2E_CLAIM_TOKEN ?? "0190e2e0-0000-7000-8000-000000000001";

export interface AppPage {
  name: string;
  path: string;
  authed: boolean;
  /// Visible once the page's data has landed. Snapshots and axe run after
  /// it, so a slow API cannot shrink what they see.
  ready: string;
  /// Lazy content below the fold, in page order: each is scrolled into view
  /// and waited for (`ready`), then the page goes back to the top. Without it
  /// a full-page capture may or may not have triggered the load, and the page
  /// height differs.
  reveal?: { at: string; ready: string }[];
  /// Emulate prefers-reduced-motion: content that moves on its own (the
  /// landing's ladder) holds its first state.
  still?: boolean;
}

const EVENT_LOADED = `text=${EVENT_NAME}`;

export const PAGES: AppPage[] = [
  // The photo reel (L9) loads on first sight. The open events moved to /events
  // (.plans/045), so the home is ready when the payers' hall is drawn: the chairs
  // are the picture now, and the big figure is not shown (.plans/049).
  {
    name: "landing",
    path: "/",
    authed: false,
    ready: ".lp-hall",
    reveal: [{ at: ".lp-reel", ready: ".lp-moment" }],
    still: true,
  },
  // `/discover` now redirects to `/events`, which shows the same list inside
  // the site frame until R4.3 (.plans/045). The baseline name stays; the shot
  // changed with the frame, so CI wrote a new one.
  // The goal globe moved here from the home page (.plans/049): wait for it.
  {
    name: "discover",
    path: "/events",
    authed: false,
    ready: EVENT_LOADED,
    reveal: [{ at: ".lp-goal-grid", ready: "#lp-countries option" }],
  },
  { name: "organizers", path: "/organizers", authed: false, ready: ".lp-lanes" },
  { name: "sponsors", path: "/sponsors", authed: false, ready: "#contact" },
  { name: "event", path: `/e/${EVENT_SLUG}`, authed: false, ready: EVENT_LOADED },
  { name: "privacy", path: "/privacy", authed: false, ready: ".pe-section-title" },
  { name: "faq", path: "/faq", authed: false, ready: ".faq-item" },
  { name: "admin", path: "/admin", authed: true, ready: EVENT_LOADED },
  // The scanner defaults to whichever active event it picks, so wait for its
  // event picker rather than a name.
  { name: "staff", path: "/staff", authed: true, ready: ".scanner-event-label" },
  { name: "ticket", path: `/ticket/${ATTENDEE_ID}?event_id=${EVENT_ID}`, authed: true, ready: EVENT_LOADED },
  // The deposit page in the site frame (.plans/046 Phase 1): the fixture's
  // THB event with nothing paid yet. THB is its only method, so the page
  // opens the PromptPay QR + slip upload directly (no chooser since pull 339).
  { name: "deposit", path: `/deposit/${ATTENDEE_ID}?event_id=${EVENT_ID}`, authed: true, ready: ".file-input-styled" },
  { name: "claim", path: `/claim/${CLAIM_TOKEN}`, authed: false, ready: EVENT_LOADED },
];

export const VIEWPORTS = [
  { name: "mobile", width: 390, height: 844 },
  { name: "desktop", width: 1440, height: 900 },
] as const;

/// Browser clock for every page: two weeks before the fixture event, so
/// countdowns and "upcoming" copy render the same on every run.
const FIXED_NOW = new Date("2030-01-01T03:00:00Z");

/// Open `target` the way a visitor would, with the dev-token session when the
/// page needs one. Third-party beacons are dropped so they cannot flake a run.
export async function openPage(page: Page, context: BrowserContext, target: AppPage, baseURL: string) {
  if (target.still) await page.emulateMedia({ reducedMotion: "reduce" });
  await page.route(/static\.cloudflareinsights\.com/, route => route.abort());
  await page.clock.setFixedTime(FIXED_NOW);
  // The first-visit privacy notice has its own test (privacy-notice.spec.ts);
  // everywhere else it would sit over every snapshot.
  await page.addInitScript(() => localStorage.setItem("bethere.privacy_notice", "1"));
  if (target.authed) {
    await context.addCookies([{ name: "event_checkin_token", value: "dev-token", url: baseURL }]);
    await page.addInitScript(() => localStorage.setItem("event_checkin_token", "dev-token"));
  }
  // Not "networkidle": the ticket and staff pages poll, so they never idle.
  await page.goto(target.path, { waitUntil: "load" });
  await page.evaluate(() => document.fonts.ready);
  await page.locator(target.ready).first().waitFor({ state: "visible" });
  for (const step of target.reveal ?? []) {
    await page.locator(step.at).scrollIntoViewIfNeeded();
    await page.locator(step.ready).first().waitFor({ state: "attached" });
  }
  if (target.reveal) await page.evaluate(() => window.scrollTo(0, 0));
  // Sibling requests (badges, counts) that land just after the main one.
  await page.waitForTimeout(750);
}
