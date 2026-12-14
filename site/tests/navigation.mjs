// Walks a built site the way a person does, on a desktop and at 375 px, before it is published.
//   node site/tests/navigation.mjs http://localhost:8099/RavenRS [folder for the screenshots]
// It drives the Google Chrome of the machine; PW_CHANNEL=chromium uses the one `playwright install` downloads.
import { chromium } from "playwright";

const base = (process.argv[2] ?? "http://localhost:8099/RavenRS").replace(/\/$/, "");
const shots = process.argv[3];
const root = new URL(base).pathname.replace(/\/$/, "");
const args = (process.env.PW_ARGS ?? "--use-angle=metal --enable-gpu --ignore-gpu-blocklist").split(" ");
const results = [];
const check = (name, ok, detail = "") => {
  results.push(ok);
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${detail && !ok ? ` (${detail})` : ""}`);
};
const browser = await chromium.launch({ args, channel: process.env.PW_CHANNEL ?? "chrome" });

async function open(context, path) {
  const page = await context.newPage();
  page.problems = [];
  page.on("pageerror", (error) => page.problems.push(String(error)));
  page.on("response", (r) => { if (r.status() >= 400 && r.url().startsWith(base)) page.problems.push(`${r.status()} ${r.url()}`); });
  const response = await page.goto(`${base}${path}`, { waitUntil: "load" });
  page.status = response?.status();
  return page;
}

/** The home page draws its title after the WebAssembly starts; the HTML for crawlers has another one. */
async function home(context, hash = "") {
  const page = await open(context, `/${hash}`);
  await page.getByRole("heading", { name: "Beautiful native interfaces" }).first().waitFor({ state: "attached", timeout: 60_000 });
  await page.waitForTimeout(1500);
  return page;
}

/** Clicks the canvas where an item of the accessibility mirror is drawn. */
async function clickDrawn(page, locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error("the item is not drawn");
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
}

const shot = (page, name) => (shots ? page.screenshot({ path: `${shots}/${name}.png` }) : undefined);
const narrow = (page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1);

/** Opens the search of the guides and goes to a result of a word. */
async function search(page, width) {
  await page.locator("site-search button[data-open-modal]").click();
  await page.locator("site-search input").fill("playground");
  const result = page.locator(".pagefind-ui__result-link").first();
  await result.waitFor({ timeout: 10_000 }).catch(() => {});
  check(`${width}: the search of the guides finds pages`, (await result.count()) > 0);
  if (!(await result.count())) return;
  await result.click();
  await page.waitForLoadState();
  check(`${width}: a result opens a guide`, new URL(page.url()).pathname.startsWith(`${root}/docs/`), page.url());
}

// Desktop
{
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await home(context);
  await shot(page, "home-1440");
  check("1440: the home page is the app on its canvas", page.status === 200 && (await page.locator("canvas").count()) > 0);
  await clickDrawn(page, page.getByRole("link", { name: "Reports" }).first());
  await page.waitForTimeout(2500);
  const title = await page.getByRole("heading", { name: "From data to a finished report" }).first().boundingBox();
  check("1440: Reports goes to its section", !!title && title.y >= 0 && title.y < 450, JSON.stringify(title));
  check("1440: the home page has no errors", page.problems.length === 0, page.problems.join(" | "));
  await page.close();
  for (const [name, path] of [["Components", "/components/"], ["Docs", "/docs/"], ["Playground", "/playground/"]]) {
    const from = await home(context);
    const there = from.waitForURL((url) => url.pathname.startsWith(root + path), { timeout: 20_000 }).catch(() => {});
    await clickDrawn(from, from.getByRole("link", { name }).first());
    await there;
    check(`1440: ${name}, on the home page, opens ${path}`, new URL(from.url()).pathname.startsWith(root + path), from.url());
    await from.close();
  }

  const docs = await open(context, "/docs/");
  await shot(docs, "docs-1440");
  const guides = await docs.$$eval("nav.sidebar a[href]", (links) => links.map((a) => a.href));
  check("1440: the sidebar lists the guides", guides.length > 40, `${guides.length}`);
  // Every link of every guide, the home page, the catalog and a component page.
  const seen = new Map();
  for (const url of [...guides, `${base}/`, `${base}/components/`, `${base}/components/button/`, `${base}/playground/`]) {
    const reply = await context.request.get(url);
    seen.set(url.split("#")[0], reply.status());
    const html = await reply.text();
    for (const [, href] of html.matchAll(/<a\b[^>]*?\shref="([^"]+)"/g)) {
      const base_ = html.match(/<base href="([^"]+)"/)?.[1];
      const link = new URL(href.replaceAll("&amp;", "&"), base_ ? new URL(base_, url) : url);
      const target = link.href.split("#")[0];
      if (target.startsWith(base) && !seen.has(target)) seen.set(target, (await context.request.get(target)).status());
    }
  }
  const broken = [...seen].filter(([, status]) => status !== 200);
  check(`1440: the ${seen.size} links of the guides, the catalog and the home page answer`, broken.length === 0, broken.slice(0, 12).join(" | "));
  await search(docs, "1440");
  check("1440: the guides have no errors", docs.problems.length === 0, docs.problems.join(" | "));
  await docs.close();

  const anchor = await open(context, "/docs/architecture/#6-5-motion");
  await anchor.waitForTimeout(600);
  const top = await anchor.evaluate(() => document.getElementById("6-5-motion")?.getBoundingClientRect().top);
  check("1440: an anchor of a guide stops at its heading", top >= 0 && top < 300, `${top}`);
  await anchor.close();

  for (const slug of ["button", "trackmap", "speedometer", "ledbar", "particlefield"]) {
    const component = await open(context, `/components/${slug}/`);
    await component.waitForTimeout(6000);
    await shot(component, `component-${slug}-1440`);
    const api = await component.$$eval("a[href]", (links) => links.map((a) => a.href).find((href) => href.includes("/api/ravenrs_widgets/")));
    check(`1440: the page of ${slug} opens, with its API`, component.status === 200 && !!api && (await context.request.get(api)).status() === 200, api);
    check(`1440: the menu of ${slug} goes to the guides`, (await component.locator(`nav.nav a[href$="/docs/"]`).count()) === 1);
    check(`1440: the page of ${slug} has no errors`, component.problems.length === 0, component.problems.join(" | "));
    await component.close();
  }
  for (const path of ["/playground/examples/button/", "/demo/", "/designer/", "/quick/", "/hello/"]) {
    const app = await open(context, path);
    await app.locator("canvas").first().waitFor({ timeout: 30_000 }).catch(() => {});
    await app.waitForTimeout(6000);
    await shot(app, `app${path.replaceAll("/", "-")}1440`);
    check(`1440: ${path} runs`, app.status === 200 && (await app.locator("canvas").count()) > 0 && app.problems.length === 0, app.problems.join(" | "));
    await app.close();
  }
  await context.close();
}

// Phone
{
  const context = await browser.newContext({ viewport: { width: 375, height: 812 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 });
  const page = await home(context);
  await shot(page, "home-375");
  check("375: the home page opens", page.status === 200 && page.problems.length === 0, page.problems.join(" | "));
  await page.close();
  const docs = await open(context, "/docs/getting-started/");
  await shot(docs, "docs-375");
  check("375: a guide fits the width", await narrow(docs));
  const menu = docs.locator(`button[popovertarget="starlight__sidebar"]`);
  const sidebar = docs.locator("#starlight__sidebar");
  await menu.click();
  await shot(docs, "menu-375");
  check("375: the menu of the guides opens", await sidebar.isVisible());
  await menu.click();
  check("375: and closes", !(await sidebar.isVisible()));
  await menu.click();
  await sidebar.locator(`a[href="${root}/components/"]`).first().scrollIntoViewIfNeeded();
  const link = sidebar.locator(`a[href="${root}/components/"]`).first();
  await link.click();
  await docs.waitForLoadState();
  check("375: and goes to the components", new URL(docs.url()).pathname === `${root}/components/`, docs.url());
  check("375: the catalog fits the width", await narrow(docs));
  await shot(docs, "components-375");
  await docs.close();
  const found = await open(context, "/docs/");
  await search(found, "375");
  await found.close();
  const component = await open(context, "/components/button/");
  await component.waitForTimeout(5000);
  check("375: a component page fits the width", (await narrow(component)) && component.problems.length === 0, component.problems.join(" | "));
  await shot(component, "component-button-375");
  await context.close();
}

await browser.close();
const failed = results.filter((ok) => !ok).length;
console.log(`\n${results.length - failed} of ${results.length} passed.`);
process.exit(failed ? 1 : 0);
