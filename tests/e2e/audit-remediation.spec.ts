import { test, expect, type Locator } from "@playwright/test";
import fs from "node:fs";

const output = "artifacts/ui-audit";

test("保存的大栏宽在 1200 像素窗口内保留完整阅读区", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  await page.goto("/");
  const shell = page.locator(".app-shell");
  const reader = page.locator(".reader");
  await expect(shell).toHaveAttribute("data-layout-breakpoint", "lg");
  await shell.evaluate((element) => {
    element.style.setProperty("--sidebar-width-px", "360px");
    element.style.setProperty("--list-width-px", "560px");
  });
  const edge = async () => reader.evaluate((element) => {
    const rect = element.getBoundingClientRect();
    return { right: Math.ceil(rect.right), width: Math.floor(rect.width) };
  });
  expect(await edge()).toEqual({ right: 1200, width: 420 });
  await page.setViewportSize({ width: 1600, height: 800 });
  expect(await edge()).toEqual({ right: 1600, width: 680 });
});

async function contrast(locator: Locator, part: "text" | "placeholder" | "indicator" = "text") {
  return locator.evaluate((element, part) => {
    const rgba = (value: string) => {
      const [r, g, b, alpha = 1] = value.match(/-?\d*\.?\d+/g)!.map(Number);
      const channels = value.startsWith("color(srgb") ? [r * 255, g * 255, b * 255] : [r, g, b];
      return { channels, alpha };
    };
    const composite = ({ channels, alpha }: ReturnType<typeof rgba>, background: number[]) =>
      channels.map((channel, i) => channel * alpha + background[i] * (1 - alpha));
    const luminance = (channels: number[]) =>
      channels.reduce((sum, channel, i) => {
        const value = channel / 255;
        return sum + [0.2126, 0.7152, 0.0722][i] *
          (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4);
      }, 0);
    const css = getComputedStyle(element);
    const ancestors: CSSStyleDeclaration[] = [];
    for (let node: Element | null = element; node; node = node.parentElement) {
      ancestors.unshift(getComputedStyle(node));
    }
    const opacity = ancestors.reduce((value, style) => value * Number(style.opacity), 1);
    if (part === "indicator") ancestors.pop();
    const background = ancestors.reduce(
      (below, style) => composite(rgba(style.backgroundColor), below),
      [255, 255, 255]
    );
    const foreground = rgba(part === "indicator" ? css.backgroundColor :
      part === "placeholder" ? getComputedStyle(element, "::placeholder").color : css.color);
    const ink = luminance(composite({ ...foreground, alpha: foreground.alpha * opacity }, background));
    const paper = luminance(background);
    return (Math.max(ink, paper) + 0.05) / (Math.min(ink, paper) + 0.05);
  }, part);
}

for (const palette of ["sand_graphite", "anthropic"]) {
  for (const mode of ["light", "dark"]) {
    test(`重要度图例、未读和界面对比度 ${palette} ${mode}`, async ({ page }) => {
      await page.addInitScript(({ palette, mode }) => {
        localStorage.setItem("mailbox.theme.v1", JSON.stringify({ palette, mode }));
      }, { palette, mode });
      await page.goto("/");
      await page.addStyleTag({ content: "* { transition-duration: 0s !important; animation-duration: 0s !important }" });
      const unread = page.locator(".message-row-unseen").first();
      await expect(unread).toBeVisible();
      const sync = page.locator(".list-sync-btn");
      await sync.hover();
      expect.soft(await contrast(sync.locator(".list-sync-label")), "同步按钮").toBeGreaterThanOrEqual(4.5);
      expect.soft(await contrast(page.locator(".message-vip-pill").first()), "VIP 标签").toBeGreaterThanOrEqual(4.5);
      const indicator = unread.locator(".unread-dot");
      expect.soft(await contrast(indicator, "indicator"), "未读标记").toBeGreaterThanOrEqual(3);
      await unread.hover();
      expect.soft(await contrast(indicator, "indicator"), "悬停时的未读标记").toBeGreaterThanOrEqual(3);
      await expect(unread.locator(".message-row-checkbox")).toHaveCSS("opacity", "1");

      await page.locator(".sidebar .nav-item-compose").click();
      expect.soft(await contrast(page.getByPlaceholder("模板名称"), "placeholder"), "模板名称").toBeGreaterThanOrEqual(4.5);
      await page.locator(".sidebar").getByRole("button", { name: "设置中心", exact: true }).click();
      await page.locator(".settings-nav").getByRole("button", { name: "AI", exact: true }).click();
      expect.soft(await contrast(page.getByPlaceholder("http://127.0.0.1:11434/v1"), "placeholder"), "AI 地址").toBeGreaterThanOrEqual(4.5);
      const legend = page.getByTestId("ai-triage-importance-legend");
      await expect(legend.locator(".importance-legend-chip")).toHaveCount(6);
      fs.mkdirSync(output, { recursive: true });
      await legend.screenshot({ path: `${output}/importance-${palette}-${mode}.png` });

      await legend.evaluate((element) => {
        const fixture = document.createElement("div");
        fixture.className = "message-list";
        fixture.dataset.testid = "scored-rows-fixture";
        for (let grade = 0; grade <= 5; grade++) {
          const row = document.createElement("div");
          row.className = "message-row message-row-scored";
          row.dataset.importance = String(grade);
          row.innerHTML = '<span class="message-main"><span class="message-preview">邮件预览</span></span>';
          fixture.append(row);
        }
        element.after(fixture);
      });
      const borders = new Set<string>();
      for (let grade = 0; grade <= 5; grade++) {
        const chip = legend.locator(`[data-importance="${grade}"]`);
        const row = page.getByTestId("scored-rows-fixture").locator(`[data-importance="${grade}"]`);
        const colors = (item: Locator) => item.evaluate((el) => {
          const css = getComputedStyle(el);
          return { stripe: css.borderLeftColor, tint: css.backgroundColor };
        });
        const normal = await colors(row);
        borders.add(normal.stripe);
        expect.soft(await colors(chip), `示例和邮件卡片 ${grade} 分`).toEqual(normal);
        expect.soft(await contrast(chip), `图例 ${grade} 分`).toBeGreaterThanOrEqual(4.5);
        expect.soft(await contrast(row.locator(".message-preview")), `邮件预览 ${grade} 分`).toBeGreaterThanOrEqual(4.5);
        await row.hover();
        expect.soft((await colors(row)).stripe).toBe(normal.stripe);
        expect.soft(await contrast(row.locator(".message-preview")), `悬停邮件预览 ${grade} 分`).toBeGreaterThanOrEqual(4.5);
        await row.evaluate((el) => el.classList.add("message-row-active"));
        expect.soft((await colors(row)).stripe).toBe(normal.stripe);
        expect.soft(await contrast(row.locator(".message-preview")), `选中邮件预览 ${grade} 分`).toBeGreaterThanOrEqual(4.5);
      }
      expect(borders.size).toBe(6);
    });
  }
}

test.describe("触控邮件列表", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("批量勾选时仍显示未读标记", async ({ page }) => {
    await page.goto("/");
    const unread = page.locator(".message-row-unseen").first();
    const checkbox = unread.locator(".message-row-checkbox");
    const indicator = unread.locator(".unread-dot");
    await expect(checkbox).toHaveCSS("opacity", "1");
    await expect(indicator).toBeVisible();
    await checkbox.check();
    await expect(checkbox).toBeChecked();
    await expect(indicator).toBeVisible();
    expect(await contrast(indicator, "indicator")).toBeGreaterThanOrEqual(3);
  });
});

test("强制配色保留未读标记和键盘焦点轮廓", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await page.goto("/");
  expect(await page.evaluate(() => matchMedia("(forced-colors: active)").matches)).toBe(true);

  const unread = page.locator(".message-row-unseen").first();
  const indicator = unread.locator(".unread-dot");
  await expect(indicator).toBeVisible();
  await expect(indicator).toHaveCSS("border-top-width", "1px");
  await expect(indicator).toHaveCSS("border-top-style", "solid");

  const opener = unread.locator(".message-open");
  await page.keyboard.press("Tab");
  await opener.focus();
  await expect(opener).toBeFocused();
  await expect(opener).toHaveCSS("outline-width", "2px");
  await expect(opener).toHaveCSS("outline-style", "solid");
});

test.describe("320 像素窄屏筛选", () => {
  test.use({ viewport: { width: 320, height: 720 }, deviceScaleFactor: 1.5, hasTouch: true, isMobile: true });

  for (const [locale, label] of [["zh-CN", "邮件快捷筛选"], ["en-US", "Quick message filters"]]) {
    test(`紧凑筛选可操作且位于窗口内 ${locale}`, async ({ page }) => {
      await page.addInitScript((value) => localStorage.setItem("mailbox.locale.v1", value), locale);
      await page.goto("/");
      await expect(page.locator(".app-shell")).toHaveAttribute("data-layout-breakpoint", "sm");
      const filter = page.getByRole("combobox", { name: label, exact: true });
      const unreadRows = page.locator(".message-row-unseen");
      const readRows = page.locator(".message-row:not(.message-row-unseen)");
      await expect(filter).toHaveValue("all");
      await expect(readRows.first()).toBeVisible();
      await expect(page.getByRole("tablist", { name: label, exact: true })).toBeHidden();

      await filter.selectOption("unread");
      await expect(unreadRows.first()).toBeVisible();
      await expect(readRows).toHaveCount(0);
      expect(await filter.evaluate((control) => {
        const bounds = control.getBoundingClientRect();
        const list = control.closest(".message-list")!.getBoundingClientRect();
        return bounds.left >= list.left && bounds.right <= list.right &&
          document.documentElement.scrollWidth === innerWidth;
      })).toBe(true);

      await filter.selectOption("all");
      await expect(readRows.first()).toBeVisible();
    });
  }
});

for (const labels of [
  { locale: "zh-CN", settings: "设置中心", sync: "同步", toggle: "开机自启动", repair: "更新启动路径", conflict: "Windows 中已有其他启动项" },
  { locale: "en-US", settings: "Settings", sync: "Sync", toggle: "Start on boot", repair: "Update startup path", conflict: "Windows has another startup entry" }
]) {
  test(`开机启动在 320 像素内显示旧路径、修复和冲突 ${labels.locale}`, async ({ page }) => {
    const oldPath = `C:\\Old Mailbox\\${"Archive".repeat(14)}\\mailbox-app.exe`;
    const currentPath = String.raw`D:\Portable Mailbox\mailbox-app.exe`;
    await page.addInitScript(({ locale, oldPath, currentPath }) => {
      localStorage.setItem("mailbox.locale.v1", locale);
      const conflict = sessionStorage.getItem("mailbox.autostart.test.conflict") === "true";
      let repaired = false;
      const active = { name: "Mailbox", source: "HKCU Run", allowed: true, owned: true };
      (window as Window & { autostartAuditInvoke?: (command: string, args?: { request?: { enabled?: boolean } }) => unknown }).autostartAuditInvoke = (command, args) => {
        if (command === "autostart_status") return {
          enabled: repaired,
          can_enable: !conflict,
          repair_available: !conflict && !repaired,
          entries: [
            { ...active, path: repaired ? currentPath : oldPath, current: repaired },
            ...(conflict ? [{ name: "Portable Mailbox", source: "Startup", path: currentPath, current: true, owned: false, allowed: true }] : [])
          ]
        };
        if (command === "autostart_set") {
          if (conflict || args?.request?.enabled !== true) throw new Error("Unexpected startup update");
          repaired = true;
          return true;
        }
      };
    }, { locale: labels.locale, oldPath, currentPath });
    // 只在审计构建的 Web Mock 边界注入启动登记，保留生产组件、布局与普通 IPC 模拟。
    await page.route("**/mock-*.js", async (route) => {
      const response = await route.fetch();
      const source = await response.text();
      const exported = /export\{([$\w]+) as mockInvoke\};/;
      expect(source).toMatch(exported);
      await route.fulfill({ response, body: source.replace(exported,
        "function autostartFixture(command,args){return window.autostartAuditInvoke(command,args) ?? $1(command,args)} export{autostartFixture as mockInvoke};") });
    });
    const openSync = async () => {
      await page.setViewportSize({ width: 1400, height: 860 });
      await page.locator(".sidebar").getByRole("button", { name: labels.settings, exact: true }).click();
      await page.locator(".settings-nav").getByRole("button", { name: labels.sync, exact: true }).click();
      await page.setViewportSize({ width: 320, height: 720 });
      await expect(page.locator(".app-shell")).toHaveAttribute("data-layout-breakpoint", "sm");
    };
    const toggle = page.getByRole("switch", { name: labels.toggle });
    const repair = page.getByRole("button", { name: labels.repair });
    const oldRegistration = page.getByText(oldPath, { exact: true });
    const measurePath = () => oldRegistration.evaluate((element) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      const text = range.getBoundingClientRect();
      return { left: text.left, right: text.right, documentWidth: document.documentElement.scrollWidth, viewportWidth: innerWidth };
    });
    const assertFitsViewport = async () => {
      const bounds = await measurePath();
      expect(bounds.left, JSON.stringify(bounds)).toBeGreaterThanOrEqual(0);
      expect(bounds.right, JSON.stringify(bounds)).toBeLessThanOrEqual(bounds.viewportWidth);
      expect(bounds.documentWidth, JSON.stringify(bounds)).toBeLessThanOrEqual(bounds.viewportWidth);
    };

    await page.goto("/");
    await openSync();
    await expect(oldRegistration).toBeVisible();
    await expect(toggle).not.toBeChecked();
    await assertFitsViewport();
    await repair.click();
    await expect(toggle).toBeChecked();
    await expect(oldRegistration).toHaveCount(0);
    await expect(page.getByText(currentPath, { exact: true })).toHaveCount(1);

    await page.evaluate(() => sessionStorage.setItem("mailbox.autostart.test.conflict", "true"));
    await page.reload();
    await openSync();
    await expect(page.getByText(labels.conflict, { exact: false })).toBeVisible();
    await expect(page.getByText(/Portable Mailbox · Startup/)).toBeVisible();
    await expect(toggle).toBeDisabled();
    await expect(repair).toHaveCount(0);
    await assertFitsViewport();
  });
}

test("保存重要度开关后重新打开设置会恢复保存值", async ({ page }) => {
  await page.goto("/");
  await page.locator(".sidebar").getByRole("button", { name: "设置中心", exact: true }).click();
  const nav = page.locator(".settings-nav");
  await nav.getByRole("button", { name: "AI", exact: true }).click();
  const settings = page.getByTestId("ai-triage-settings");
  const toggle = settings.getByRole("switch", { name: "卡片显示重要度", exact: true });
  await expect(toggle).toBeChecked();
  await toggle.uncheck();
  await settings.getByRole("button", { name: /保存/ }).click();
  await expect(settings.getByText("已保存", { exact: false })).toBeVisible();
  await nav.getByRole("button", { name: "外观", exact: true }).click();
  await nav.getByRole("button", { name: "AI", exact: true }).click();
  await expect(toggle).toBeEnabled();
  await expect(toggle).not.toBeChecked();
});

test("撰写会话、密码输入和窄屏设置闭环", async ({ page }) => {
  fs.mkdirSync(output, { recursive: true });
  await page.goto("/");
  await expect(page).toHaveTitle("Mailbox");
  const reader = page.locator(".reader");
  await reader.getByRole("button", { name: "回复", exact: true }).click();
  await expect(reader.getByLabel("收件人", { exact: true })).toHaveValue(/support@mailbox\.com/);
  await page.locator(".sidebar .nav-item-compose").click();
  await expect(reader.getByLabel("收件人", { exact: true })).toHaveValue("");
  await expect(reader.getByLabel("主题", { exact: true })).toHaveValue("");
  await page.locator(".sidebar").getByRole("button", { name: "设置中心", exact: true }).click();
  await page.locator(".settings-nav").getByRole("button", { name: "安全", exact: true }).click();
  await page.getByRole("switch", { name: /^应用锁定/ }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.locator("input[type=password]")).toHaveCount(2);
  await dialog.screenshot({ path: `${output}/password-dialog.png` });
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  await page.emulateMedia({ colorScheme: "light" });
  await expect(page.locator("html")).toHaveAttribute("data-theme-mode", "light");
  await page.screenshot({ path: `${output}/desktop-light.png` });
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.locator("html")).toHaveAttribute("data-theme-mode", "dark");
  await page.screenshot({ path: `${output}/desktop-dark.png` });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator(".app-shell")).toHaveAttribute("data-layout-breakpoint", "sm");
  await expect(reader).toBeVisible();
  await expect(page.locator(".message-list")).toBeHidden();
  await page.screenshot({ path: `${output}/mobile-security.png` });
  await page.getByRole("button", { name: "返回设置分类", exact: true }).click();
  await expect(page.locator(".message-list")).toBeVisible();
  await expect(reader).toBeHidden();
  await page.locator(".settings-nav").getByRole("button", { name: "同步", exact: true }).click();
  await expect(page.getByLabel("缓存上限（GiB）", { exact: true })).toHaveValue("2");
  await expect(page.locator(".message-list")).toBeHidden();
  await page.screenshot({ path: `${output}/mobile-cache.png` });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test("页面重载后恢复选中邮件和设置分类", async ({ page }) => {
  await page.goto("/");
  const selectedRow = page.locator('[data-message-open][aria-current="true"]');
  await expect(selectedRow).toHaveCount(1);
  const initialSelection = await page.evaluate(() => JSON.parse(localStorage.getItem("mailbox.workspace.v1") ?? "null")?.selectedMessageId);
  await page.locator("[data-message-open]").nth(1).click();
  await expect(selectedRow).toHaveCount(1);
  const selectedSubject = await selectedRow.locator(".message-subject").innerText();
  const savedSelection = await page.evaluate(() => JSON.parse(localStorage.getItem("mailbox.workspace.v1") ?? "null")?.selectedMessageId);
  expect(Boolean(savedSelection && savedSelection !== initialSelection)).toBe(true);
  await page.reload();
  await expect(selectedRow.locator(".message-subject")).toHaveText(selectedSubject);

  await page.locator(".sidebar").getByRole("button", { name: "设置中心", exact: true }).click();
  await page.locator(".settings-nav").getByRole("button", { name: "同步", exact: true }).click();
  await expect(page.getByLabel("缓存上限（GiB）", { exact: true })).toBeEnabled();
  await page.reload();
  await expect(page.getByLabel("缓存上限（GiB）", { exact: true })).toBeEnabled();
});

test("失效的智能文件夹保留原账户范围并可改绑和重新排序", async ({ page }) => {
  await page.addInitScript(() => {
    const key = "mailbox.mock.savedSearches.v1";
    if (localStorage.getItem(key)) return;
    localStorage.setItem(key, JSON.stringify([
      { id: "active-scope", account_id: null, name: "全部项目", query: "is:unread", color: null, sort_order: 10 },
      { id: "missing-scope", account_id: "removed-account", name: "旧账号项目", query: "has:attachment", color: null, sort_order: 20 },
    ]));
  });
  await page.goto("/");
  const pane = page.locator(".sidebar .sidebar-smart-folders");
  const entries = pane.locator(".sidebar-smart-chip-btn");
  await expect(entries.first()).toHaveText("全部项目");
  await expect(entries.last()).toBeDisabled();
  await expect(entries.last()).toContainText("账户已不可用");
  await pane.getByRole("button", { name: "编辑智能文件夹 旧账号项目", exact: true }).click();
  const scope = pane.getByRole("combobox", { name: "账户范围", exact: true });
  await expect(scope).toHaveValue("removed-account");
  await expect(pane.getByRole("button", { name: "保存", exact: true })).toBeDisabled();

  await scope.selectOption({ index: 2 });
  const selectedAccount = await scope.inputValue();
  expect(selectedAccount).not.toBe("");
  await pane.getByRole("spinbutton", { name: "排序（数字越小越靠前）" }).fill("5");
  await pane.getByRole("button", { name: "保存", exact: true }).click();
  await expect(entries.first()).toContainText("旧账号项目");
  await expect(entries.first()).toBeEnabled();

  await page.reload();
  await expect(entries.first()).toContainText("旧账号项目");
  await pane.getByRole("button", { name: "编辑智能文件夹 旧账号项目", exact: true }).click();
  await expect(scope).toHaveValue(selectedAccount);
});
