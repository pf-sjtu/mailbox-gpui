import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { chromium, expect } from "@playwright/test";
import { build, preview } from "vite";

const outDir = "tmp/mail-reader-overflow-dist";
const input = fileURLToPath(new URL("./mail-reader-overflow.html", import.meta.url));
await build({ build: { outDir, emptyOutDir: false, rollupOptions: { input } }, logLevel: "error" });
const server = await preview({ build: { outDir }, preview: { host: "127.0.0.1", port: 0 } });
try {
  const { port } = server.httpServer.address();
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  try {
    for (const allowed of [false, true]) {
      const page = await browser.newPage({ viewport: { width: 1000, height: 720 } });
      let requests = 0;
      let releaseImage;
      const imageReady = new Promise((resolve) => { releaseImage = resolve; });
      await page.route("https://mailbox-audit.test/delayed.svg", async (route) => {
        requests++;
        await imageReady;
        await route.fulfill({ contentType: "image/svg+xml", body: '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="420"/>' });
      });
      await page.goto(`http://127.0.0.1:${port}/tests/manual/mail-reader-overflow.html${allowed ? "?allowed" : ""}`, { waitUntil: "domcontentloaded" });
      const frame = page.locator('iframe[title="邮件正文"]');
      const height = () => frame.evaluate((node) => node.clientHeight);
      const innerPosition = () => frame.evaluate((node) => node.contentWindow.scrollY);
      const tailVisible = () => frame.evaluate((node) => {
        const tail = node.contentDocument.querySelector("section:last-child p:last-child");
        const bottom = tail.getBoundingClientRect().bottom;
        return bottom > 0 && bottom <= node.clientHeight;
      });
      await expect.poll(height).toBeGreaterThan(1000);
      const beforeImage = await height();
      releaseImage();
      if (allowed) await expect.poll(height).toBeGreaterThan(beforeImage + 200);
      const afterImage = await height();

      await page.setViewportSize({ width: 540, height: 720 });
      await expect(frame).toHaveAttribute("scrolling", "auto");
      assert(await height() < 720);
      await page.mouse.move(260, 300);
      await page.mouse.wheel(0, 65000);
      await expect.poll(tailVisible).toBe(true);
      await page.keyboard.press("Tab");
      await expect(frame).toBeFocused();
      await page.keyboard.press("Home");
      await expect.poll(innerPosition).toBe(0);
      await page.keyboard.press("ArrowDown");
      await expect.poll(innerPosition).toBeGreaterThan(0);
      await page.keyboard.press("End");
      await expect.poll(tailVisible).toBe(true);
      await page.keyboard.press("Control+k");
      assert(!await page.evaluate(() => window.forwardedKeys.includes("ArrowDown")));
      assert(await page.evaluate(() => window.forwardedKeys.includes("k")));

      await page.emulateMedia({ media: "print" });
      await expect.poll(height).toBeGreaterThan(20000);
      await page.emulateMedia({ media: "screen" });
      await expect.poll(height).toBeLessThan(720);

      await page.setViewportSize({ width: 1000, height: 720 });
      await expect(frame).toHaveAttribute("scrolling", "no");
      await expect.poll(height).toBeCloseTo(afterImage, -1);
      await page.setViewportSize({ width: 540, height: 720 });
      await expect(frame).toHaveAttribute("scrolling", "auto");
      await page.evaluate(() => window.openShortFixture());
      await expect(frame).toHaveAttribute("scrolling", "no");
      await expect(frame).toHaveAttribute("sandbox", "allow-same-origin");
      await expect(frame.contentFrame().getByText("短邮件正文")).toBeVisible();
      if (!allowed) {
        await page.setViewportSize({ width: 1000, height: 720 });
        await page.evaluate(() => window.openResponsiveFixture());
        await expect(frame.contentFrame().getByText("响应式邮件正文")).toBeVisible();
        await expect.poll(() => frame.evaluate((node) => node.clientHeight)).toBeGreaterThan(700);
        const widths = await frame.evaluate(async (node) => {
          const widths = new Set();
          const card = node.contentDocument.querySelector(".card");
          // 等待自动测高完成初始收敛，再检查静止阅读状态。
          await new Promise((resolve) => setTimeout(resolve, 250));
          const until = performance.now() + 500;
          while (performance.now() < until) {
            widths.add(Math.round(card.getBoundingClientRect().width));
            await new Promise(requestAnimationFrame);
          }
          return [...widths];
        });
        assert.equal(widths.length, 1, `邮件正文宽度反复变化：${widths.join(", ")}`);
      }
      assert.equal(requests, allowed ? 1 : 0);
      console.log(`长正文、键盘与恢复模式通过，允许图片=${allowed}`);
      await page.close();
    }
  } finally { await browser.close(); }
} finally { await server.close(); }
