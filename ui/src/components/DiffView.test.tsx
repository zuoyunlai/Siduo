import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { DiffView } from "./DiffView";
import { computeLineDiff } from "../diff/lines";

vi.mock("../diff/lines", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../diff/lines")>();
  return { ...actual, computeLineDiff: vi.fn(actual.computeLineDiff) };
});

describe("DiffView", () => {
  afterEach(cleanup);

  it("renders the path and changed lines", () => {
    render(<DiffView path="src/a.ts" oldText={"a\nb\nc"} newText={"a\nx\nc"} />);

    expect(screen.getByText("src/a.ts")).toBeInTheDocument();
    expect(screen.getByText("-b")).toBeInTheDocument();
    expect(screen.getByText("+x")).toBeInTheDocument();
  });

  it("copies the path and toggles the full diff", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    render(<DiffView path="src/a.ts" oldText="a" newText="b" />);

    fireEvent.click(screen.getByRole("button", { name: "复制路径" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("src/a.ts"));

    fireEvent.click(screen.getByRole("button", { name: "显示全部" }));
    expect(screen.getByRole("button", { name: "收起" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    expect(screen.getByRole("button", { name: "显示全部" })).toBeInTheDocument();
  });

  it("copies a unified diff", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    render(<DiffView path="a.txt" oldText={"a\nb"} newText={"a\nc"} />);

    fireEvent.click(screen.getByRole("button", { name: "复制差异" }));

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith(" a\n-b\n+c"),
    );
  });

  it("shows added and removed line counts", () => {
    render(<DiffView path="src/a.ts" oldText={"a\nb"} newText={"a\nc"} />);

    expect(screen.getByText("+1")).toBeInTheDocument();
    expect(screen.getByText("-1")).toBeInTheDocument();
  });

  it("toggles the shared wrap preference", () => {
    render(<DiffView path="src/a.ts" oldText="a" newText="b" />);

    const button = screen.getByRole("button", { name: "自动换行" });
    const initial = button.getAttribute("aria-pressed");

    fireEvent.click(button);
    expect(button.getAttribute("aria-pressed")).not.toBe(initial);
    fireEvent.click(button);
    expect(button.getAttribute("aria-pressed")).toBe(initial);
  });

  it("falls back to the path for oversized diffs", () => {
    const big = Array.from({ length: 2001 }, (_, index) => `line ${index}`).join(
      "\n",
    );

    render(<DiffView path="big.txt" oldText="a" newText={big} />);

    expect(screen.getByText("big.txt")).toBeInTheDocument();
    expect(screen.getByText("文件过大，仅显示路径")).toBeInTheDocument();
  });

  it("only recomputes the line diff when the inputs change", () => {
    const compute = vi.mocked(computeLineDiff);
    compute.mockClear();
    const view = render(
      <DiffView path="src/a.ts" oldText={"a\nb\nc"} newText={"a\nx\nc"} />,
    );
    expect(compute).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "显示全部" }));
    expect(compute).toHaveBeenCalledTimes(1);

    view.rerender(
      <DiffView path="src/a.ts" oldText={"a\nb\nc"} newText={"a\nx\nc"} />,
    );
    expect(compute).toHaveBeenCalledTimes(1);

    view.rerender(
      <DiffView path="src/a.ts" oldText={"a\nb\nc"} newText={"a\ny\nc"} />,
    );
    expect(compute).toHaveBeenCalledTimes(2);
  });
});
