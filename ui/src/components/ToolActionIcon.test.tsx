import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/react";
import {
  ArrowRightLeft,
  Atom,
  FilePlus,
  FileText,
  FolderOpen,
  Globe,
  Pencil,
  Repeat,
  Search,
  Terminal,
  Trash2,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { hasEnglishTranslation, setLanguage } from "../i18n";
import { TOOL_ACTION_ICON, ToolActionIcon } from "./ToolActionIcon";
import type { ToolAction } from "../toolTitle";

function iconMarkup(icon: LucideIcon): string {
  const Icon = icon;
  const { container } = render(<Icon className="h-3.5 w-3.5" />);
  return container.querySelector("svg")?.innerHTML ?? "";
}

describe("ToolActionIcon", () => {
  afterEach(() => {
    cleanup();
    setLanguage("zh");
  });

  it("maps every action to one icon and a theme semantic colour", () => {
    const expected: Record<ToolAction, { icon: LucideIcon; className: string }> = {
      read: { icon: FileText, className: "text-info" },
      edit: { icon: Pencil, className: "text-warning" },
      write: { icon: FilePlus, className: "text-success" },
      delete: { icon: Trash2, className: "text-destructive" },
      move: { icon: ArrowRightLeft, className: "text-muted-foreground" },
      list: { icon: FolderOpen, className: "text-muted-foreground" },
      search: { icon: Search, className: "text-info" },
      execute: { icon: Terminal, className: "text-info" },
      fetch: { icon: Globe, className: "text-info" },
      think: { icon: Atom, className: "text-primary" },
      switch_mode: { icon: Repeat, className: "text-muted-foreground" },
    };

    expect(Object.keys(TOOL_ACTION_ICON).sort()).toEqual(
      Object.keys(expected).sort(),
    );
    for (const [action, spec] of Object.entries(expected)) {
      const mapped = TOOL_ACTION_ICON[action as ToolAction];
      expect(mapped.icon).toBe(spec.icon);
      expect(mapped.className).toBe(spec.className);
    }
  });

  it("has an English translation for every action label", () => {
    for (const spec of Object.values(TOOL_ACTION_ICON)) {
      expect(hasEnglishTranslation(spec.labelKey), spec.labelKey).toBe(true);
    }
  });

  it("renders the mapped icon with its semantic colour and tooltip", () => {
    for (const action of Object.keys(TOOL_ACTION_ICON) as ToolAction[]) {
      const spec = TOOL_ACTION_ICON[action];
      const { container, unmount } = render(<ToolActionIcon action={action} />);
      const svg = container.querySelector("svg");
      expect(svg, action).not.toBeNull();
      expect(svg?.innerHTML, action).toBe(iconMarkup(spec.icon));
      const wrapper = container.querySelector("[title]");
      expect(wrapper?.className, action).toContain(spec.className);
      expect(wrapper?.getAttribute("title"), action).toBe(
        TOOL_ACTION_ICON[action].labelKey,
      );
      unmount();
    }
  });

  it("localizes the tooltip", () => {
    setLanguage("en");
    const { container } = render(<ToolActionIcon action="read" />);
    expect(container.querySelector("[title]")?.getAttribute("title")).toBe(
      "Read",
    );
  });

  it("renders nothing for an unknown action", () => {
    const { container } = render(<ToolActionIcon />);
    expect(container.querySelector("svg")).toBeNull();
    expect(container.firstChild).toBeNull();
  });
});
