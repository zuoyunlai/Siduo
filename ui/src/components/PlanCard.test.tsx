import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { PlanCard } from "./PlanCard";
import { MessageBubble } from "./MessageBubble";
import { setLanguage } from "../i18n";
import type { TranscriptItem } from "../acp/transcript";

type PlanItem = Extract<TranscriptItem, { kind: "plan" }>;

function planItem(overrides: Partial<PlanItem> = {}): PlanItem {
  return {
    kind: "plan",
    id: "plan-1",
    entries: [
      { content: "扫描仓库", status: "completed", priority: "high" },
      { content: "实现改动", status: "in_progress", priority: "medium" },
      { content: "运行测试", status: "pending", priority: "low" },
    ],
    ...overrides,
  };
}

describe("PlanCard", () => {
  afterEach(() => {
    cleanup();
    setLanguage("zh");
  });

  it("renders Chinese labels and progress count", () => {
    render(<PlanCard item={planItem()} />);
    expect(
      screen.getByRole("region", { name: "执行计划" }),
    ).toBeInTheDocument();
    expect(screen.getByText("1/3 已完成")).toBeInTheDocument();
    expect(screen.getByText("扫描仓库")).toBeInTheDocument();
    expect(screen.getByText("进行中")).toBeInTheDocument();
    expect(screen.getByText("高优先级")).toBeInTheDocument();
    expect(screen.getByText("低优先级")).toBeInTheDocument();
  });

  it("renders English labels when the language is English", () => {
    setLanguage("en");
    render(<PlanCard item={planItem()} />);
    expect(
      screen.getByRole("region", { name: "Execution plan" }),
    ).toBeInTheDocument();
    expect(screen.getByText("1/3 completed")).toBeInTheDocument();
    expect(screen.getByText("In progress")).toBeInTheDocument();
    expect(screen.getByText("High priority")).toBeInTheDocument();
  });

  it("renders a markdown plan and hides an empty plan", () => {
    const { container } = render(
      <PlanCard
        item={planItem({
          entries: [],
          markdown: "## 步骤\n- 做一件事",
          planId: "p1",
        })}
      />,
    );
    expect(screen.getByText("步骤")).toBeInTheDocument();
    expect(container.firstChild).not.toBeNull();

    cleanup();
    const empty = render(<PlanCard item={planItem({ entries: [] })} />);
    expect(empty.container.firstChild).toBeNull();
  });

  it("renders through MessageBubble for plan transcript items", () => {
    render(<MessageBubble item={planItem()} />);
    expect(screen.getByText("实现改动")).toBeInTheDocument();
  });
});
