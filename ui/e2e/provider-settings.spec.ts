import { expect, test } from "@playwright/test";
import { mockDesktop } from "./desktop-ipc";
import { FAKE_AGENT_WS_URL } from "./ports.mjs";
import { expectAgentReply } from "./reply";

test("adds a custom provider in settings and chats with it immediately", async ({
  page,
}) => {
  await mockDesktop(page, { acpUrl: FAKE_AGENT_WS_URL });
  await page.goto("/");

  await page.getByRole("button", { name: /^设置 \(/ }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await dialog.getByRole("button", { name: "模型", exact: true }).click();
  await expect(dialog.getByText("DeepSeek", { exact: true })).toBeVisible();

  await dialog.getByRole("button", { name: "添加模型供应商" }).click();
  await dialog.getByLabel("供应商 ID").fill("e2e-provider");
  await dialog.getByLabel("显示名称").fill("E2E Provider");
  await dialog
    .getByLabel("API 地址")
    .fill("https://api.e2e.example/v1/chat/completions");
  await dialog.getByLabel("环境变量名").fill("E2E_PROVIDER_KEY");
  await dialog.getByLabel("模型名称 1").fill("e2e-model");
  await dialog.locator("#provider-api-key").fill("sk-e2e");
  await dialog.getByRole("button", { name: "保存", exact: true }).click();
  await expect(
    dialog.getByRole("button", { name: "编辑 E2E Provider" }),
  ).toBeVisible();
  await dialog.getByRole("button", { name: "关闭设置" }).click();
  await expect(dialog).toBeHidden();

  await page.getByRole("button", { name: /^新建会话/ }).click();
  const model = page.getByRole("button", { name: "模型", exact: true });
  await expect(model).toHaveAttribute("title", "DeepSeek/fake-1");
  await model.click();
  await page.getByRole("button", { name: /^厂商/ }).click();
  await page.getByRole("button", { name: "E2E Provider", exact: true }).click();
  await expect(model).toHaveAttribute("title", "E2E Provider/e2e-model");

  const composer = page.getByPlaceholder("发送消息，/ 调用指令");
  await composer.fill("hello");
  await composer.press("Enter");
  await expectAgentReply(page);
});
