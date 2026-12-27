import { redactText } from "./redaction";

function describeError(error: unknown): string {
  if (error instanceof Error) {
    return redactText(`${error.message}\n${error.stack ?? ""}`.trim());
  }
  return redactText(String(error));
}

export function logError(scope: string, error: unknown): void {
  console.error(`[siduo:${scope}] ${describeError(error)}`);
}

export function logWarn(scope: string, error: unknown): void {
  console.warn(`[siduo:${scope}] ${describeError(error)}`);
}

export function logInfo(scope: string, message: string): void {
  console.info(`[siduo:${scope}] ${redactText(message)}`);
}
