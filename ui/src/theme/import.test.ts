import { describe, expect, it } from "vitest";
import { normalizeTheme } from "./import";
import { ThemeValidationError, validateTheme } from "./validate";

const registryItem = {
  name: "留白",
  type: "registry:style",
  css: {
    "@layer base": { body: { "letter-spacing": "var(--tracking-normal)" } },
  },
  cssVars: {
    theme: {
      "font-sans": "Inter, system-ui, sans-serif",
      radius: "0.375rem",
      "tracking-tight": "calc(var(--tracking-normal) - 0.025em)",
      "tracking-normal": "0em",
    },
    light: {
      background: "oklch(1 0 0)",
      primary: "oklch(0.5731 0.1886 259.8529)",
      "chart-1": "oklch(0.62 0.19 260)",
      sidebar: "oklch(0.98 0 0)",
      radius: "0.375rem",
      "letter-spacing": "0em",
      "shadow-sm": "hsl(0 0% 0% / 0.05) 0px 1px 2px 0px",
    },
    dark: {
      background: "oklch(0.145 0 0)",
      primary: "oklch(0.8 0.12 260)",
    },
  },
};

describe("normalizeTheme", () => {
  it("normalizes a full Ztheme registry item", () => {
    const result = normalizeTheme(registryItem);

    expect(result.theme.name).toBe("留白");
    expect(result.theme.cssVars.theme?.["--font-sans"]).toBe(
      "Inter, system-ui, sans-serif",
    );
    expect(result.theme.cssVars.theme?.["--radius"]).toBe("0.375rem");
    expect(result.theme.cssVars.light?.["--background"]).toBe("oklch(1 0 0)");
    expect(result.theme.cssVars.light?.["--primary"]).toBe(
      "oklch(0.5731 0.1886 259.8529)",
    );
    expect(result.theme.cssVars.dark?.["--primary"]).toBe(
      "oklch(0.8 0.12 260)",
    );
    expect(() => validateTheme(result.theme)).not.toThrow();
  });

  it("drops variables Zoder does not render", () => {
    const result = normalizeTheme(registryItem);

    expect(result.theme.cssVars.light?.["--chart-1"]).toBe("oklch(0.62 0.19 260)");
    expect(result.theme.cssVars.light?.["--sidebar"]).toBe("oklch(0.98 0 0)");
    expect(result.theme.cssVars.light?.["--letter-spacing"]).toBe("0em");
    expect(result.theme.cssVars.theme?.["--tracking-tight"]).toBe(
      "calc(var(--tracking-normal) - 0.025em)",
    );
    expect(result.theme.cssVars.theme?.["--tracking-normal"]).toBe("0em");
    expect(result.ignored).toEqual([]);
  });

  it("accepts the compatibility variable JSON", () => {
    const result = normalizeTheme({
      cssVars: {
        light: { "--primary": "oklch(0.6 0.1 200)" },
        dark: { "--primary": "oklch(0.8 0.1 200)" },
      },
    });

    expect(result.theme.cssVars.light).toEqual({
      "--primary": "oklch(0.6 0.1 200)",
    });
    expect(result.ignored).toEqual([]);
  });

  it("ignores unknown sections instead of failing the whole import", () => {
    const result = normalizeTheme({
      name: "Brands",
      cssVars: {
        light: { "--primary": "oklch(0.6 0.1 200)" },
        brands: { "--primary": "oklch(0.7 0.1 200)" },
      },
    });

    expect(result.theme.cssVars.light?.["--primary"]).toBe(
      "oklch(0.6 0.1 200)",
    );
  });

  it("accepts Ztheme shadow base parameters with validation", () => {
    const result = normalizeTheme({
      name: "Shadow",
      cssVars: {
        light: {
          "--background": "oklch(1 0 0)",
          "shadow-color": "#1A1024",
          "shadow-opacity": "0.18",
          "shadow-blur": "24px",
          "shadow-spread": "-6px",
          "shadow-offset-x": "6px",
          "shadow-offset-y": "10px",
          "shadow-sm": "6px 10px 24px -6px hsl(270 38% 10% / 0.18)",
        },
        dark: {
          "--background": "oklch(0.145 0 0)",
          "shadow-color": "#000000",
        },
      },
    });

    expect(result.theme.cssVars.light?.["--shadow-color"]).toBe("#1A1024");
    expect(result.theme.cssVars.light?.["--shadow-opacity"]).toBe("0.18");
    expect(result.theme.cssVars.light?.["--shadow-blur"]).toBe("24px");
    expect(result.theme.cssVars.light?.["--shadow-spread"]).toBe("-6px");
    expect(result.theme.cssVars.light?.["--shadow-offset-x"]).toBe("6px");
    expect(result.theme.cssVars.light?.["--shadow-offset-y"]).toBe("10px");
    expect(result.theme.cssVars.light?.["--shadow-sm"]).toBe(
      "6px 10px 24px -6px hsl(270 38% 10% / 0.18)",
    );
    expect(result.theme.cssVars.dark?.["--shadow-color"]).toBe("#000000");
    expect(result.ignored).toEqual([]);
    expect(() => validateTheme(result.theme)).not.toThrow();
  });

  it("accepts status semantic colours, chart and sidebar-primary tokens", () => {
    const result = normalizeTheme({
      name: "Status",
      cssVars: {
        light: {
          "--background": "oklch(1 0 0)",
          "--success": "oklch(0.6 0.14 160)",
          "--success-foreground": "oklch(0.98 0.01 160)",
          "--warning": "oklch(0.7 0.15 70)",
          "--warning-foreground": "oklch(0.98 0.01 70)",
          "--info": "oklch(0.6 0.13 240)",
          "--info-foreground": "oklch(0.98 0.01 240)",
          "--chart-2": "oklch(0.62 0.19 260)",
          "--sidebar-primary": "oklch(0.5 0.1 200)",
          "--sidebar-primary-foreground": "oklch(0.98 0.01 200)",
          "--sidebar-ring": "oklch(0.7 0.1 200)",
          "--border-width": "2px",
        },
        dark: {
          "--success": "oklch(0.78 0.15 160)",
          "--warning": "oklch(0.85 0.16 85)",
          "--info": "oklch(0.78 0.13 235)",
        },
      },
    });

    expect(result.ignored).toEqual([]);
    expect(result.theme.cssVars.light?.["--success"]).toBe(
      "oklch(0.6 0.14 160)",
    );
    expect(result.theme.cssVars.light?.["--warning-foreground"]).toBe(
      "oklch(0.98 0.01 70)",
    );
    expect(result.theme.cssVars.light?.["--info"]).toBe("oklch(0.6 0.13 240)");
    expect(result.theme.cssVars.light?.["--chart-2"]).toBe(
      "oklch(0.62 0.19 260)",
    );
    expect(result.theme.cssVars.light?.["--sidebar-primary"]).toBe(
      "oklch(0.5 0.1 200)",
    );
    expect(result.theme.cssVars.light?.["--sidebar-ring"]).toBe(
      "oklch(0.7 0.1 200)",
    );
    expect(result.theme.cssVars.light?.["--border-width"]).toBe("2px");
    expect(result.theme.cssVars.dark?.["--warning"]).toBe(
      "oklch(0.85 0.16 85)",
    );
  });

  it("still rejects illegal values for the newly supported variables", () => {
    expect(() =>
      normalizeTheme({ cssVars: { light: { "--warning": "red" } } }),
    ).toThrow(ThemeValidationError);
    expect(() =>
      normalizeTheme({
        cssVars: { light: { "--background": "oklch(1 0 0)", "--letter-spacing": "10px" } },
      }),
    ).toThrow(ThemeValidationError);
    expect(() =>
      normalizeTheme({
        cssVars: { light: { "--background": "oklch(1 0 0)", "--border-width": "10em" } },
      }),
    ).toThrow(ThemeValidationError);
    expect(() =>
      normalizeTheme({
        cssVars: { light: { "--background": "oklch(1 0 0)", "--shadow-opacity": "2" } },
      }),
    ).toThrow(ThemeValidationError);
    expect(() =>
      normalizeTheme({
        cssVars: { light: { "--background": "oklch(1 0 0)", "--shadow-blur": "2em" } },
      }),
    ).toThrow(ThemeValidationError);
    expect(() =>
      normalizeTheme({
        cssVars: { light: { "--background": "oklch(1 0 0)", "--shadow-color": "url(x)" } },
      }),
    ).toThrow(ThemeValidationError);
    expect(() =>
      normalizeTheme({
        cssVars: {
          light: { "--background": "oklch(1 0 0)", "--tracking-tight": "calc(1px + 2px)" },
        },
      }),
    ).toThrow(ThemeValidationError);
    expect(() =>
      normalizeTheme({
        cssVars: {
          light: {
            "--background": "oklch(1 0 0)",
            "--tracking-tight": "calc(var(--tracking-normal) - 0.025em); url(x)",
          },
        },
      }),
    ).toThrow(ThemeValidationError);
  });

  it("still rejects a supported colour that is not oklch", () => {
    expect(() =>
      normalizeTheme({ cssVars: { light: { primary: "red" } } }),
    ).toThrow(ThemeValidationError);
  });

  it("rejects a theme with no supported variables", () => {
    expect(() =>
      normalizeTheme({ cssVars: {}, css: "body { display: none }" }),
    ).toThrow(ThemeValidationError);
  });
});
