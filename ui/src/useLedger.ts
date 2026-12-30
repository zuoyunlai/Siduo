import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { parseLedger, type Ledger } from "./ledger";
import { useT } from "./i18n";

export const LEDGER_PATH = ".siduo/sdd/ledger.json";

const MISSING_FILE =
  /not found|no such file|不存在|找不到指定的文件|找不到指定的路径|os error 2|os error 3/i;

interface LedgerRead {
  text?: string;
  error?: unknown;
}

/**
 * In-flight read shared by the chat panels that mount together on the same
 * workspace/revision (SubagentPanel + TaskLedger). Cleared as soon as the
 * request settles so a later mount or test always reads fresh data.
 */
let inflight: { key: string; promise: Promise<LedgerRead> } | null = null;

function readLedger(workspace: string, revision: number): Promise<LedgerRead> {
  const key = `${workspace}\u0000${revision}`;
  if (inflight?.key === key) return inflight.promise;
  const promise = invoke<string>("read_workspace_file", {
    workspace,
    relative: LEDGER_PATH,
  }).then(
    (text): LedgerRead => ({ text }),
    (error): LedgerRead => ({ error }),
  );
  const entry = { key, promise };
  inflight = entry;
  void promise.then(() => {
    if (inflight === entry) inflight = null;
  });
  return promise;
}

export function useLedger(
  workspace: string | null,
  revision = 0,
  enabled = true,
) {
  const t = useT();
  const [ledger, setLedger] = useState<Ledger | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const loadedWorkspace = useRef<string | null | undefined>(undefined);

  useEffect(() => {
    let cancelled = false;
    setError(null);
    if (loadedWorkspace.current !== workspace) {
      loadedWorkspace.current = workspace;
      setLedger(null);
    }
    setLoaded(false);
    if (!enabled || !isTauri() || !workspace) {
      setLedger(null);
      setLoaded(true);
      return;
    }
    void readLedger(workspace, revision).then(({ text, error: readError }) => {
      if (cancelled) return;
      if (readError !== undefined) {
        setLedger(null);
        const message =
          readError instanceof Error ? readError.message : String(readError);
        if (!MISSING_FILE.test(message)) {
          setError(message);
        }
      } else {
        const parsed = parseLedger(text ?? "");
        setLedger(parsed);
        if (!parsed) setError(t("账本格式无法解析"));
      }
      setLoaded(true);
    });
    return () => {
      cancelled = true;
    };
    // Language changes must not refetch; `t` is only used for the parse error.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [workspace, revision, enabled]);

  return { ledger, error, loaded };
}
