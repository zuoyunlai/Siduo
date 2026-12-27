import { beforeEach, describe, expect, it, vi } from "vitest";

const { createHighlighterCoreMock } = vi.hoisted(() => ({
  createHighlighterCoreMock: vi.fn(),
}));

vi.mock("shiki/core", () => ({
  createHighlighterCore: createHighlighterCoreMock,
}));

vi.mock("shiki/engine/javascript", () => ({
  createJavaScriptRegexEngine: () => ({}),
}));

vi.mock("@shikijs/themes/github-light", () => ({ default: {} }));
vi.mock("@shikijs/themes/github-dark", () => ({ default: {} }));
vi.mock("@shikijs/langs/go", () => ({ default: {} }));

import { highlightTokens } from "./highlight";

function fakeHighlighter() {
  return {
    codeToTokens: (source: string) => ({
      tokens: [[{ content: source, offset: 0 }]],
    }),
  };
}

describe("highlightTokens", () => {
  beforeEach(() => {
    createHighlighterCoreMock.mockReset();
  });

  /**
   * A rejected load used to stay in the highlighter cache, so every later
   * attempt for that language replayed the rejected promise and the language
   * stayed broken until the app restarted.
   */
  it("reloads a language whose first highlighter load failed", async () => {
    createHighlighterCoreMock
      .mockRejectedValueOnce(new Error("load failed"))
      .mockResolvedValueOnce(fakeHighlighter());

    await expect(highlightTokens("const a = 1;", "go")).rejects.toThrow(
      "load failed",
    );
    expect(createHighlighterCoreMock).toHaveBeenCalledTimes(1);

    const tokens = await highlightTokens("const a = 1;", "go");

    expect(createHighlighterCoreMock).toHaveBeenCalledTimes(2);
    expect(tokens).toEqual([[{ content: "const a = 1;", offset: 0 }]]);
  });
});
