/**
 * Mailbox E2E 测试（UI结构验证）
 *
 * 注意：Playwright MCP 是浏览器工具，无法连接 Tauri 桌面应用的 WebView。
 * 要测试带后端数据的完整流程，需要使用 tauri-driver + WebDriver 协议。
 * 本文件测试前端 UI 结构和交互，不依赖后端数据。
 *
 * 默认由 playwright.config.ts 启动生产构建预览(localhost:1420)。
 * 运行方式：pnpm exec playwright test tests/e2e/mailbox-backend.spec.ts
 */

import { test, expect } from "@playwright/test";

const BASE_URL = "http://localhost:1420";

test.beforeEach(async ({ page }) => {
  await page.goto(BASE_URL);
  await page.waitForLoadState("domcontentloaded");
  await page.waitForTimeout(800);
});

test.describe("UI 结构验证", () => {
  test("页面加载后显示正确的 UI 结构", async ({ page }) => {
    // 三栏布局
    await expect(page.locator('[aria-label="账户与文件夹导航"]')).toBeVisible();
    await expect(page.locator('[aria-label="邮件列表"]')).toBeVisible();
    await expect(page.locator('[aria-label="阅读窗格"]')).toBeVisible();
  });

  test("导航按钮全部可见", async ({ page }) => {
    await expect(page.locator(".nav-item-compose")).toBeVisible();
    await expect(page.getByRole("button", { name: "统一收件箱" })).toBeVisible();
    await expect(page.getByRole("button", { name: "临时邮箱" })).toBeVisible();
    await expect(page.getByRole("button", { name: "设置中心" })).toBeVisible();
  });

  test("mock 降级数据正确显示", async ({ page }) => {
    const messageList = page.getByLabel("邮件列表");
    await expect(page.getByRole("heading", { name: "统一收件箱" })).toBeVisible();
    await expect(messageList.locator(".message-row").filter({ hasText: "Mailbox Team" })).toBeVisible();
    await expect(messageList.getByText("测试用户").first()).toBeVisible();
  });

  test("搜索框可交互", async ({ page }) => {
    const searchBox = page.getByRole("searchbox", { name: "搜索邮件" });
    await expect(searchBox).toBeVisible();
    await searchBox.fill("测试");
    await expect(searchBox).toHaveValue("测试");
  });
});

test.describe("设置中心导航", () => {
  test("设置页面正确显示", async ({ page }) => {
    await page.getByRole("button", { name: "设置中心" }).click();
    await page.waitForTimeout(500);

    await expect(page.getByRole("heading", { name: "设置中心" })).toBeVisible();
    await expect(page.getByText(/最近保存|需重新登录/).first()).toBeVisible();
  });

  test("设置导航项全部可见", async ({ page }) => {
    await page.getByRole("button", { name: "设置中心" }).click();
    await page.waitForTimeout(500);

    const sections = ["账户", "同步", "通知", "签名", "安全", "外观", "AI"];
    for (const section of sections) {
      await expect(page.getByText(section).first()).toBeVisible();
    }
  });

  test("点击同步设置项", async ({ page }) => {
    await page.getByRole("button", { name: "设置中心" }).click();
    await page.waitForTimeout(500);

    await page.getByText("同步").first().click();
    await page.waitForTimeout(300);
    await expect(page.getByText("自动同步")).toBeVisible();
  });

  test("点击外观设置项", async ({ page }) => {
    await page.getByRole("button", { name: "设置中心" }).click();
    await page.waitForTimeout(500);

    await page.getByText("外观").first().click();
    await page.waitForTimeout(300);
    await expect(page.getByText("配色")).toBeVisible();
  });
});

test.describe("响应式布局", () => {
  test("桌面端三栏布局", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    const shell = page.locator(".app-shell");
    await expect(shell).toHaveAttribute("data-layout-breakpoint", "lg");
  });

  test("移动端单栏布局", async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    const shell = page.locator(".app-shell");
    await expect(shell).toHaveAttribute("data-layout-breakpoint", "sm");
  });
});
