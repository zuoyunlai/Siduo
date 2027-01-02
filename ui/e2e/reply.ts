import { expect, type Locator, type Page } from "@playwright/test";

/**
 * The fake agent answers every prompt with `你好`, a `shell` card and then
 * `完成`. `transcript.ts` keeps assistant text that arrives after a tool call as
 * its own item so it never jumps above the card, so a finished turn shows two
 * text blocks instead of one bubble reading `你好完成`.
 */
export function replyBlock(page: Page, text: "你好" | "完成"): Locator {
  return page.getByTestId("message-list").getByText(text, { exact: true });
}

/** Both text blocks of a finished fake-agent turn are on screen. */
export async function expectAgentReply(
  page: Page,
  timeout = 5000,
): Promise<void> {
  // The user's own prompt may also be `你好`; the reply block always renders
  // after it, so the last match is the assistant one.
  await expect(replyBlock(page, "你好").last()).toBeVisible({ timeout });
  await expect(replyBlock(page, "完成")).toBeVisible({ timeout });
}
