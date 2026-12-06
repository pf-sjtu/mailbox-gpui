/**
 * Mailbox E2E 自动化测试
 *
 * 默认由 playwright.config.ts 启动生产构建预览(localhost:1420)。
 * 运行方式：pnpm exec playwright test tests/e2e/mailbox.spec.ts
 */

import { test, expect, type Page } from "@playwright/test";

const BASE_URL = "http://localhost:1420";

test.describe("Mailbox 基础功能", () => {
  test.beforeEach(async ({ page }) => {
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");
  });

  test("页面加载正确，标题为 Mailbox", async ({ page }) => {
    await expect(page).toHaveTitle("Mailbox");
  });

  test("三栏布局正确渲染", async ({ page }) => {
    // 侧边栏
    const sidebar = page.locator('[aria-label="账户与文件夹导航"]');
    await expect(sidebar).toBeVisible();

    // 邮件列表
    const messageList = page.locator('[aria-label="邮件列表"]');
    await expect(messageList).toBeVisible();

    // 阅读窗格
    const reader = page.locator('[aria-label="阅读窗格"]');
    await expect(reader).toBeVisible();
  });

  test("品牌标识显示正确", async ({ page }) => {
    await expect(page.locator(".brand")).toHaveText("Mailbox");
    await expect(page.locator(".brand-subtitle")).toHaveText("本地多邮箱");
  });

  test("导航按钮全部可见", async ({ page }) => {
    // 撰写按钮
    await expect(page.locator(".nav-item-compose")).toBeVisible();
    // 统一收件箱（侧栏导航）
    await expect(page.getByRole("button", { name: "统一收件箱" })).toBeVisible();
    // 临时邮箱
    await expect(page.getByRole("button", { name: "临时邮箱" })).toBeVisible();
    // 设置中心
    await expect(page.getByRole("button", { name: "设置中心" })).toBeVisible();
  });

  test("统一收件箱显示 mock 降级数据", async ({ page }) => {
    const messageList = page.getByLabel("邮件列表");
    await expect(page.getByRole("heading", { name: "统一收件箱" })).toBeVisible();
    await expect(page.getByText("3 封邮件")).toBeVisible();
    await expect(messageList.locator(".message-row").filter({ hasText: "Mailbox Team" })).toBeVisible();
    await expect(messageList.getByText("测试用户").first()).toBeVisible();
  });

  test("阅读窗格显示默认选中邮件", async ({ page }) => {
    const reader = page.getByLabel("阅读窗格");
    await expect(reader.getByRole("heading", { name: "欢迎使用 Mailbox 客户端！" })).toBeVisible();
    await expect(reader.getByRole("button", { name: "回复", exact: true })).toBeVisible();
  });

  test("mock 列表滚动后选择邮件仍对应阅读窗格", async ({ page }) => {
    const list = page.locator(".message-stack");
    await list.evaluate((element) => { element.scrollTop = element.scrollHeight; });
    const target = page.locator(".message-row").filter({ hasText: "下季度星舰" });
    await target.click();
    await expect(page.getByLabel("阅读窗格").getByRole("heading", { name: "关于下季度星舰测试的通知" })).toBeVisible();
    await page.screenshot({ path: "artifacts/mock-list-scroll-selection.png", fullPage: false });
  });

  test("搜索框存在且可输入", async ({ page }) => {
    const searchBox = page.getByRole("searchbox", { name: "搜索邮件" });
    await expect(searchBox).toBeVisible();
    await searchBox.fill("测试搜索");
    await expect(searchBox).toHaveValue("测试搜索");
  });

  test("立即同步按钮存在", async ({ page }) => {
    const syncButton = page.getByText("立即同步");
    await expect(syncButton).toBeVisible();
    await expect(syncButton).toBeEnabled();
  });

  test("内嵌撰写工作区可打开并填写", async ({ page }) => {
    await page.getByRole("button", { name: "撰写" }).click();
    const workspace = page.getByRole("region", { name: "撰写邮件" });
    await expect(workspace).toBeVisible();
    await workspace.getByPlaceholder("逗号分隔多个地址").fill("support@mailbox.com");
    await workspace.getByLabel("主题").fill("E2E 草稿");
    const body = workspace.getByRole("textbox", { name: "正文" });
    await body.fill("这是一封浏览器生产预览下的撰写验证草稿。");
    await expect(body).toHaveValue("这是一封浏览器生产预览下的撰写验证草稿。");
    await workspace.getByRole("button", { name: "关闭" }).click();
    await expect(workspace).toBeHidden();
  });

  test("临时邮箱工作区在未配置时给出设置入口", async ({ page }) => {
    await page.getByRole("button", { name: "临时邮箱" }).click();
    const reader = page.getByLabel("阅读窗格");
    await expect(reader.getByRole("heading", { name: "概览" })).toBeVisible();
    await expect(page.getByLabel("邮件列表").getByRole("button", { name: "打开设置" })).toBeVisible();
  });
});

test.describe("设置中心导航", () => {
  test.beforeEach(async ({ page }) => {
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");
    // 点击设置按钮
    await page.getByRole("button", { name: "设置中心" }).click();
  });

  test("设置页面正确显示", async ({ page }) => {
    // 设置中心标题（在内容区域，非侧栏）
    await expect(page.getByRole("heading", { name: "设置中心" })).toBeVisible();
    await expect(page.getByText(/最近保存|需重新登录/).first()).toBeVisible();
  });

  test("设置导航项全部可见", async ({ page }) => {
    const sections = ["账户", "同步", "通知", "签名", "安全", "外观", "AI"];
    for (const section of sections) {
      await expect(page.getByText(section).first()).toBeVisible();
    }
  });

  test("账户设置页面正确显示", async ({ page }) => {
    // 等待设置内容区域加载
    const reader = page.getByLabel("阅读窗格");
    await expect(reader.getByRole("heading", { name: "账户", exact: true })).toBeVisible();
    await expect(reader.getByRole("heading", { name: "测试用户" })).toBeVisible();
    await expect(reader.getByRole("heading", { name: "只读账户" })).toBeVisible();
    await expect(page.getByRole("button", { name: "添加账户" })).toBeVisible();
  });

  test("点击同步设置项", async ({ page }) => {
    await page.getByText("同步").first().click();
    await expect(page.getByText("自动同步")).toBeVisible();
  });

  test("点击通知设置项", async ({ page }) => {
    await page.getByText("通知").first().click();
    await expect(page.getByText("系统通知")).toBeVisible();
  });

  test("点击外观设置项", async ({ page }) => {
    await page.getByText("外观").first().click();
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

  test("平板端折叠侧栏", async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 800 });
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    const shell = page.locator(".app-shell");
    await expect(shell).toHaveAttribute("data-layout-breakpoint", "md");
  });

  test("移动端单栏布局", async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    const shell = page.locator(".app-shell");
    await expect(shell).toHaveAttribute("data-layout-breakpoint", "sm");
  });

  test("移动端顶部导航栏显示", async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    const topNav = page.locator(".mobile-top-nav");
    await expect(topNav).toBeVisible();
  });
});

test.describe("主题系统", () => {
  test("默认主题正确应用", async ({ page }) => {
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    const root = page.locator(":root");
    // 默认应该是浅色模式
    await expect(root).toHaveAttribute("data-theme-mode", "light");
  });
});

test.describe("无障碍访问", () => {
  test("所有区域有正确的 ARIA 标签", async ({ page }) => {
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    await expect(page.locator('[aria-label="账户与文件夹导航"]')).toBeVisible();
    await expect(page.locator('[aria-label="邮件列表"]')).toBeVisible();
    await expect(page.locator('[aria-label="阅读窗格"]')).toBeVisible();
  });

  test("搜索框有正确的 ARIA 标签", async ({ page }) => {
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    const searchBox = page.getByRole("searchbox", { name: "搜索邮件" });
    await expect(searchBox).toBeVisible();
  });

  test("按钮有正确的 ARIA 标签", async ({ page }) => {
    await page.goto(BASE_URL);
    await page.waitForLoadState("domcontentloaded");

    await expect(page.getByRole("button", { name: "折叠侧栏" })).toBeVisible();
    await expect(page.getByRole("button", { name: "立即同步" })).toBeVisible();
  });
});
