/**
 * A close reason travels on the error object raised by the WebSocket stream so
 * concurrent connections cannot overwrite each other's reason.
 */
export interface AcpCloseReasonCarrier {
  acpCloseReason?: string;
}

export function createAcpClosedError(reason: string): Error {
  return Object.assign(new Error("ACP connection closed"), {
    acpCloseReason: reason.trim(),
  } satisfies AcpCloseReasonCarrier);
}

export function acpCloseReasonOf(error: unknown): string | null {
  if (!error || typeof error !== "object") return null;
  const reason = (error as AcpCloseReasonCarrier).acpCloseReason;
  return typeof reason === "string" && reason.trim() ? reason.trim() : null;
}
