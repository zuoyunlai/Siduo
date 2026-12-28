import { expect, test } from "@playwright/test";
import {
  FAKE_AGENT_HTTP_URL,
  FAKE_AGENT_WS_URL,
  RESUME_AGENT_HTTP_URL,
  RESUME_AGENT_WS_URL,
} from "./ports.mjs";

const composerPlaceholder = "发送消息，/ 调用指令";
const resumeBootstrap = `/?acp=${RESUME_AGENT_WS_URL}&token=test-token&cwd=C%3A%5C`;
const defaultBootstrap = `/?acp=${FAKE_AGENT_WS_URL}&token=test-token&cwd=C%3A%5C`;

interface CallEntry {
  method: string;
  sessionId: string | null;
}

async function fetchCalls(
  request: import("@playwright/test").APIRequestContext,
  baseUrl: string,
): Promise<CallEntry[]> {
  const response = await request.get(`${baseUrl}/__calls`);
  return (await response.json()) as CallEntry[];
}

test.describe("session resume (resume-only fake agent)", () => {
  test("opens an existing session through session/resume and keeps the local view", async ({
    page,
    request,
  }) => {
    await request.post(`${RESUME_AGENT_HTTP_URL}/__calls/reset`);
    await page.goto(resumeBootstrap);

    // Build a local conversation so there is a live view to preserve.
    await page.getByRole("button", { name: /^新建会话/ }).click();
    const composer = page.getByPlaceholder(composerPlaceholder);
    await composer.fill("resume-local-view");
    await composer.press("Enter");
    await expect(
      page.getByTestId("message-list").getByText("resume-local-view"),
    ).toBeVisible();
    await expect(
      page.getByTestId("message-list").getByText("你好完成"),
    ).toBeVisible({ timeout: 15_000 });

    // Opening an existing session must send session/resume. There is no replay,
    // so the server-side history never appears in the view.
    await page.getByRole("button", { name: /^Fake 会话/ }).click();
    await expect(
      page.getByTestId("message-list").getByText("历史问题"),
    ).toHaveCount(0);
    await expect(
      page.getByTestId("message-list").getByText("历史回答"),
    ).toHaveCount(0);
    await expect
      .poll(
        async () => {
          const calls = await fetchCalls(request, RESUME_AGENT_HTTP_URL);
          return calls.filter(
            (call) =>
              call.method === "session/resume" &&
              call.sessionId === "fake-session-1",
          ).length;
        },
        { timeout: 10_000 },
      )
      .toBeGreaterThanOrEqual(1);

    const afterResume = await fetchCalls(request, RESUME_AGENT_HTTP_URL);
    expect(
      afterResume.filter((call) => call.method === "session/load"),
    ).toHaveLength(0);

    // Switching back to the local conversation resumes it too, and the
    // in-process snapshot keeps the transcript that was never replayed.
    await page.getByRole("button", { name: /^resume-local-view/ }).click();
    await expect(
      page.getByTestId("message-list").getByText("你好完成"),
    ).toBeVisible({ timeout: 10_000 });
    await expect(
      page.getByTestId("message-list").getByText("resume-local-view"),
    ).toBeVisible();
    await expect
      .poll(
        async () => {
          const calls = await fetchCalls(request, RESUME_AGENT_HTTP_URL);
          return calls.filter((call) => call.method === "session/resume")
            .length;
        },
        { timeout: 10_000 },
      )
      .toBeGreaterThanOrEqual(2);
    const finalCalls = await fetchCalls(request, RESUME_AGENT_HTTP_URL);
    expect(
      finalCalls.filter((call) => call.method === "session/load"),
    ).toHaveLength(0);
  });

  test("default fake agent (loadSession: true) still restores through session/load", async ({
    page,
    request,
  }) => {
    const before = await fetchCalls(request, FAKE_AGENT_HTTP_URL);
    const priorLoads = before.filter(
      (call) =>
        call.method === "session/load" && call.sessionId === "fake-session-1",
    ).length;

    await page.goto(defaultBootstrap);
    await page.getByRole("button", { name: /^Fake 会话/ }).click();
    // session/load replays the persisted transcript into the view.
    await expect(
      page.getByTestId("message-list").getByText("历史问题"),
    ).toBeVisible();
    await expect(
      page.getByTestId("message-list").getByText("历史回答"),
    ).toBeVisible();
    await expect
      .poll(
        async () => {
          const calls = await fetchCalls(request, FAKE_AGENT_HTTP_URL);
          return calls.filter(
            (call) =>
              call.method === "session/load" &&
              call.sessionId === "fake-session-1",
          ).length;
        },
        { timeout: 10_000 },
      )
      .toBeGreaterThan(priorLoads);

    const after = await fetchCalls(request, FAKE_AGENT_HTTP_URL);
    expect(
      after.filter((call) => call.method === "session/resume"),
    ).toHaveLength(0);
  });
});
