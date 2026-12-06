/**
 * Real Chromium probe for mail link open (cross-iframe realm).
 * Exit 0 only if plain click + ctrl-click open https URL.
 */
import { createServer } from "node:http";
import { readFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const __dirname = dirname(fileURLToPath(import.meta.url));
const root = join(__dirname, "../..");
const require = createRequire(join(root, "package.json"));

function loadPlaywright() {
  try {
    return require("playwright");
  } catch {
    const candidates = [
      join(root, "node_modules/.pnpm/playwright@1.60.0/node_modules/playwright")
    ];
    for (const c of candidates) {
      if (existsSync(join(c, "package.json"))) return require(c);
    }
    throw new Error("playwright package not found");
  }
}

const { chromium } = loadPlaywright();
const html = readFileSync(join(__dirname, "mail-link-open-probe.html"), "utf8");

const server = createServer((_req, res) => {
  res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
  res.end(html);
});

await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address();
const url = `http://127.0.0.1:${port}/`;

const browser = await chromium.launch({ headless: true });
const page = await browser.newPage();
page.on("console", (msg) => console.log("[page]", msg.text()));

const results = [];

async function runCase(name, openMode) {
  await page.goto(url);
  await page.waitForFunction(() => window.__frame != null);
  await page.waitForTimeout(350);
  await page.evaluate(() => {
    window.__opened.length = 0;
    window.__lastOpened = null;
    window.__tryWire();
  });

  const access = await page.evaluate(() => {
    const doc = window.__frame.contentDocument;
    const a = doc?.querySelector("a[data-safe-href]");
    return {
      hasDoc: !!doc,
      hasBody: !!doc?.body,
      linkCount: doc ? doc.querySelectorAll("a[data-safe-href]").length : 0,
      // 关键：子节点对父 Element 的 instanceof
      childInstanceofParentElement: a instanceof Element,
      nodeType: a?.nodeType
    };
  });
  console.log(`\n=== ${name} access ===`, access);

  const link = page.frameLocator("#frame").locator("a[data-safe-href]");
  await link.waitFor({ state: "visible", timeout: 3000 });

  if (openMode === "ctrl-click") {
    await link.click({ modifiers: ["Control"] });
  } else {
    await link.click();
  }

  await page.waitForTimeout(100);
  const opened = await page.evaluate(() => window.__opened.slice());
  console.log(`=== ${name} opened ===`, opened);

  const ok = opened.includes("https://example.com/from-probe");
  // 同时断言：跨 realm instanceof 为 false（证明我们踩过的坑仍存在于浏览器）
  const realmBugPresent = access.childInstanceofParentElement === false;
  results.push({ name, openMode, opened, ok, access, realmBugPresent });
}

try {
  await runCase("plain-click", "plain");
  await runCase("ctrl-click", "ctrl-click");
} finally {
  await browser.close();
  server.close();
}

console.log("\n======== SUMMARY ========");
let failed = 0;
for (const r of results) {
  console.log(
    r.ok ? "PASS" : "FAIL",
    r.name,
    "opened=",
    r.opened,
    "crossRealmInstanceofFalse=",
    r.realmBugPresent
  );
  if (!r.ok) failed += 1;
}
if (!results.every((r) => r.realmBugPresent)) {
  console.log(
    "NOTE: browser did not show cross-realm instanceof=false; duck-typing still required defensively"
  );
}
process.exit(failed ? 1 : 0);

