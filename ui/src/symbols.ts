import { invoke, isTauri } from "@tauri-apps/api/core";
import { translate } from "./i18n";

export interface WorkspaceSymbol {
  name: string;
  kind: string;
  file: string;
  line: number;
  signature: string;
}

export function symbolKindLabel(kind: string): string {
  switch (kind) {
    case "function":
      return translate("函数");
    case "method":
      return translate("方法");
    case "class":
      return translate("类");
    case "interface":
      return translate("接口");
    case "type":
      return translate("类型");
    case "enum":
      return translate("枚举");
    case "struct":
      return translate("结构体");
    case "trait":
      return "Trait";
    case "module":
      return translate("模块");
    case "const":
      return translate("常量");
    case "static":
      return translate("静态");
    case "var":
      return translate("变量");
    case "macro":
      return translate("宏");
    case "impl":
      return translate("实现");
    default:
      return kind;
  }
}

export async function indexWorkspaceSymbols(workspace: string): Promise<void> {
  if (!isTauri() || !workspace) return;
  await invoke("index_workspace", { workspace });
}

export async function searchWorkspaceSymbols(
  workspace: string,
  query: string,
  limit = 40,
): Promise<WorkspaceSymbol[]> {
  if (!isTauri() || !workspace) return [];
  return invoke<WorkspaceSymbol[]>("search_symbols", {
    workspace,
    query,
    limit,
  });
}

export async function fileOutline(
  workspace: string,
  relative: string,
): Promise<WorkspaceSymbol[]> {
  if (!isTauri() || !workspace || !relative) return [];
  return invoke<WorkspaceSymbol[]>("file_outline", { workspace, relative });
}

export async function updateWorkspaceFiles(
  workspace: string,
  paths: string[],
): Promise<void> {
  if (!isTauri() || !workspace) return;
  const [relative, ...relatives] = paths.filter(Boolean);
  if (!relative) return;
  await invoke(
    "update_workspace_file",
    relatives.length > 0
      ? { workspace, relative, relatives }
      : { workspace, relative },
  );
}

export async function updateWorkspaceFile(
  workspace: string,
  relative: string,
): Promise<void> {
  await updateWorkspaceFiles(workspace, [relative]);
}
