import { describe, expect, it } from "vitest";
import { mergeGooseSkillLayers } from "./gooseSkills";
import type { SkillEntry } from "./skills";

function skill(
  name: string,
  path: string,
  global: boolean,
  extra: Partial<SkillEntry> = {},
): SkillEntry {
  return {
    type: "skill",
    name,
    description: name,
    content: "body",
    path,
    global,
    writable: true,
    ...extra,
  };
}

describe("mergeGooseSkillLayers", () => {
  it("keeps Host entries authoritative and merges read-only RPC layers by goose priority", () => {
    const host = [
      skill("shared", "G:\\work\\.agents\\skills\\shared", false),
      skill("global-host", "C:\\Users\\me\\.agents\\skills\\global-host", true),
    ];
    const rpc = [
      skill("shared", "G:\\work\\.agents\\skills\\shared", false),
      skill("shared", "G:\\work\\.agents\\plugins\\p\\skills\\shared", false, {
        writable: false,
      }),
      skill("global-only", "C:\\Users\\me\\.agents\\skills\\global-only", true),
      skill("shared", "builtin://skills/shared", true, {
        type: "builtinSkill",
      }),
    ];

    const merged = mergeGooseSkillLayers(host, rpc);

    expect(merged.map((entry) => entry.name)).toEqual([
      "shared",
      "shared",
      "global-host",
      "global-only",
      "shared",
    ]);
    expect(merged[0]).toMatchObject({ hostManaged: true });
    expect(merged[0].properties?.shadowed).toBeUndefined();
    expect(merged[1].properties?.shadowed).toBe(true);
    expect(merged[1].hostManaged).toBe(false);
    expect(merged[2].hostManaged).toBe(true);
    expect(merged[2].properties?.shadowed).toBeUndefined();
    expect(merged[3].properties?.shadowed).toBeUndefined();
    expect(merged[4].properties?.shadowed).toBe(true);
    expect(merged[4].path).toBe("builtin://skills/shared");
    // The duplicate RPC entry for the Host-managed path is replaced, not duplicated.
    expect(
      merged.filter((entry) => entry.path === "G:\\work\\.agents\\skills\\shared"),
    ).toHaveLength(1);
    // Read-only RPC layers stay non-Host-managed.
    expect(merged[3].hostManaged).toBe(false);
  });

  it("normalizes verbatim and trailing-slash paths so one skill is not duplicated", () => {
    const host = [
      skill("shared", "\\\\?\\G:\\work\\.agents\\skills\\shared", false),
    ];
    const rpc = [
      skill("shared", "G:/work/.agents/skills/shared/", false),
    ];
    const merged = mergeGooseSkillLayers(host, rpc);
    expect(merged).toHaveLength(1);
    expect(merged[0].hostManaged).toBe(true);
  });

  it("lets a project skill shadow a same-name global Host skill", () => {
    const host = [
      skill("same", "G:\\work\\.agents\\skills\\same", false),
      skill("same", "C:\\Users\\me\\.agents\\skills\\same", true),
    ];
    const merged = mergeGooseSkillLayers(host, []);
    expect(merged).toHaveLength(2);
    expect(merged[0].global).toBe(false);
    expect(merged[1].properties?.shadowed).toBe(true);
  });
});
