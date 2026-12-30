import type { Stream } from "@agentclientprotocol/sdk/unstable";
import { createAcpClosedError } from "./closeReason";

export interface AcpSocket {
  send(data: string): void;
  addEventListener(
    type: string,
    listener: (event: { data?: unknown; reason?: unknown }) => void,
  ): void;
  removeEventListener?(
    type: string,
    listener: (event: { data?: unknown; reason?: unknown }) => void,
  ): void;
  close(): void;
  /** Bytes still queued by the browser WebSocket transport. */
  bufferedAmount?: number;
}

const MAX_PENDING_FRAMES = 4096;
const MAX_PENDING_CHARS = 16 * 1024 * 1024;
const WRITE_HIGH_WATER = 8 * 1024 * 1024;
const WRITE_POLL_MS = 16;

export function createWebSocketStream(socket: AcpSocket): Stream {
  let closed = false;
  let finished = false;
  let socketDone = false;
  let closeError: Error | undefined;
  let controller: ReadableStreamDefaultController<unknown> | null = null;
  const queue: string[] = [];
  let head = 0;
  let queuedChars = 0;
  const cleanups: Array<() => void> = [];

  const detach = () => {
    for (const cleanup of cleanups.splice(0)) cleanup();
  };
  const closeSocket = () => {
    detach();
    try {
      socket.close();
    } catch {
      // Closing an already-closed socket is a no-op.
    }
  };

  const fail = (error: Error) => {
    if (finished) return;
    finished = true;
    closed = true;
    const active = controller;
    controller = null;
    queue.length = 0;
    head = 0;
    queuedChars = 0;
    closeSocket();
    try {
      active?.error(error);
    } catch {
      // The consumer cancelled the stream first.
    }
  };

  // Only parse and enqueue frames while the consumer has room. Frames that
  // arrive meanwhile stay as raw strings in a bounded queue; exceeding the
  // bound fails the stream instead of growing without limit.
  const pump = () => {
    if (finished || !controller) return;
    while (
      queue.length > head &&
      controller.desiredSize !== null &&
      controller.desiredSize > 0
    ) {
      const raw = queue[head];
      head += 1;
      queuedChars -= raw.length;
      let message: unknown;
      try {
        message = JSON.parse(raw);
      } catch {
        fail(new Error("invalid ACP frame"));
        return;
      }
      try {
        controller.enqueue(message);
      } catch {
        return;
      }
    }
    if (head === queue.length) {
      queue.length = 0;
      head = 0;
    } else if (head > 64 && head * 2 >= queue.length) {
      queue.splice(0, head);
      head = 0;
    }
    if (queue.length === head && socketDone) {
      finished = true;
      const active = controller;
      controller = null;
      try {
        if (closeError) active.error(closeError);
        else active.close();
      } catch {
        // The consumer cancelled the stream first.
      }
    }
  };

  const onClose = (event?: { reason?: unknown }) => {
    if (closed) return;
    closed = true;
    socketDone = true;
    const reason =
      typeof event?.reason === "string" ? event.reason.trim() : "";
    if (reason) closeError = createAcpClosedError(reason);
    detach();
    pump();
  };

  const readable = new ReadableStream({
    start(ctrl) {
      controller = ctrl;
      const onMessage = (event: { data?: unknown }) => {
        if (closed) return;
        if (typeof event.data !== "string") {
          fail(new Error("invalid ACP frame"));
          return;
        }
        queue.push(event.data);
        queuedChars += event.data.length;
        if (
          queue.length - head > MAX_PENDING_FRAMES ||
          queuedChars > MAX_PENDING_CHARS
        ) {
          fail(new Error("ACP frame backlog exceeded"));
          return;
        }
        pump();
      };
      const onError = () => fail(new Error("websocket error"));

      socket.addEventListener("message", onMessage);
      socket.addEventListener("close", onClose);
      socket.addEventListener("error", onError);
      cleanups.push(
        () => socket.removeEventListener?.("message", onMessage),
        () => socket.removeEventListener?.("close", onClose),
        () => socket.removeEventListener?.("error", onError),
      );
    },
    pull() {
      pump();
    },
    cancel() {
      closed = true;
      finished = true;
      controller = null;
      queue.length = 0;
      head = 0;
      queuedChars = 0;
      closeSocket();
    },
  });

  const shutdown = () => {
    closed = true;
    socketDone = true;
    if (!finished) {
      finished = true;
      const active = controller;
      controller = null;
      try {
        active?.close();
      } catch {
        // The consumer cancelled the stream first.
      }
    }
    queue.length = 0;
    head = 0;
    queuedChars = 0;
    closeSocket();
  };

  const waitForDrain = async () => {
    while (
      !closed &&
      typeof socket.bufferedAmount === "number" &&
      socket.bufferedAmount >= WRITE_HIGH_WATER
    ) {
      await new Promise((resolve) => setTimeout(resolve, WRITE_POLL_MS));
    }
  };

  const writable = new WritableStream({
    async write(message) {
      if (closed) throw new Error("websocket closed");
      await waitForDrain();
      if (closed) throw new Error("websocket closed");
      socket.send(JSON.stringify(message));
    },
    close() {
      shutdown();
    },
    abort() {
      shutdown();
    },
  });

  return { readable, writable };
}
