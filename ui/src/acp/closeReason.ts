let lastCloseReason: string | null = null;

/** Records the WebSocket close reason the server sent with its close frame. */
export function setAcpCloseReason(reason: string): void {
  lastCloseReason = reason.trim() || null;
}

export function clearAcpCloseReason(): void {
  lastCloseReason = null;
}

export function getAcpCloseReason(): string | null {
  return lastCloseReason;
}
