import { describe, expect, it, vi } from "vitest";
import { createWebSocketStream, type AcpSocket } from "./stream";

class FakeSocket implements AcpSocket {
  sent: string[] = [];
  closeCount = 0;
  bufferedAmount?: number;
  private listeners = new Map<string, Set<(event: { data?: string; reason?: unknown }) => void>>();

  send(data: string) {
    this.sent.push(data);
  }

  addEventListener(type: string, listener: (event: { data?: string; reason?: unknown }) => void) {
    const set = this.listeners.get(type) ?? new Set();
    set.add(listener);
    this.listeners.set(type, set);
  }

  removeEventListener(
    type: string,
    listener: (event: { data?: string; reason?: unknown }) => void,
  ) {
    this.listeners.get(type)?.delete(listener);
  }

  listenerCount(type: string): number {
    return this.listeners.get(type)?.size ?? 0;
  }

  close() {
    this.closeCount += 1;
    this.emit("close", {});
  }

  emit(type: string, event: { data?: string; reason?: unknown }) {
    for (const listener of this.listeners.get(type) ?? []) {
      listener(event);
    }
  }
}

describe("createWebSocketStream", () => {
  it("parses incoming message frames into JSON-RPC objects", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    socket.emit("message", {
      data: JSON.stringify({ jsonrpc: "2.0", id: 1, result: {} }),
    });

    await expect(reader.read()).resolves.toEqual({
      done: false,
      value: { jsonrpc: "2.0", id: 1, result: {} },
    });
  });

  it("serializes outgoing objects into single JSON frames", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const writer = stream.writable.getWriter();

    await writer.write({ jsonrpc: "2.0", id: 2, method: "initialize" });

    expect(socket.sent).toEqual([
      JSON.stringify({ jsonrpc: "2.0", id: 2, method: "initialize" }),
    ]);
  });

  it("closes the readable side only once", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    expect(() => {
      socket.close();
      socket.close();
    }).not.toThrow();
    await expect(reader.read()).resolves.toEqual({
      done: true,
      value: undefined,
    });
    expect(socket.listenerCount("message")).toBe(0);
  });

  it("carries the close frame reason on the error that rejects the stream", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    socket.emit("close", { reason: "ticket expired" });

    await expect(reader.read()).rejects.toMatchObject({
      message: "ACP connection closed",
      acpCloseReason: "ticket expired",
    });
  });

  it("keeps a plain close without a reason as a clean end of stream", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    socket.emit("close", { reason: "   " });

    await expect(reader.read()).resolves.toEqual({
      done: true,
      value: undefined,
    });
  });

  it("delivers frames in order when they arrive faster than the reader consumes them", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    for (const id of [1, 2, 3]) {
      socket.emit("message", {
        data: JSON.stringify({ jsonrpc: "2.0", id, result: {} }),
      });
    }

    for (const id of [1, 2, 3]) {
      await expect(reader.read()).resolves.toEqual({
        done: false,
        value: { jsonrpc: "2.0", id, result: {} },
      });
    }
  });

  it("fails the stream instead of buffering an unbounded frame backlog", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    for (let id = 0; id < 5000; id += 1) {
      socket.emit("message", {
        data: JSON.stringify({ jsonrpc: "2.0", id, result: {} }),
      });
    }

    await expect(reader.read()).rejects.toThrow("ACP frame backlog exceeded");
    expect(socket.closeCount).toBe(1);
  });

  it("waits for a saturated socket to drain before writing", async () => {
    vi.useFakeTimers();
    try {
      const socket = new FakeSocket();
      socket.bufferedAmount = 16 * 1024 * 1024;
      const stream = createWebSocketStream(socket);
      const writer = stream.writable.getWriter();

      const pending = writer.write({ jsonrpc: "2.0", id: 7, method: "ping" });
      await Promise.resolve();
      expect(socket.sent).toEqual([]);

      socket.bufferedAmount = 0;
      await vi.advanceTimersByTimeAsync(40);
      await pending;
      expect(socket.sent).toEqual([
        JSON.stringify({ jsonrpc: "2.0", id: 7, method: "ping" }),
      ]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("rejects a write waiting for drain when the socket closes", async () => {
    vi.useFakeTimers();
    try {
      const socket = new FakeSocket();
      socket.bufferedAmount = 16 * 1024 * 1024;
      const stream = createWebSocketStream(socket);
      const writer = stream.writable.getWriter();

      const pending = writer.write({ jsonrpc: "2.0", id: 8, method: "ping" });
      const rejection = expect(pending).rejects.toThrow("websocket closed");
      await Promise.resolve();
      socket.close();
      await vi.advanceTimersByTimeAsync(40);
      await rejection;
    } finally {
      vi.useRealTimers();
    }
  });

  it("ignores messages that arrive after close", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    socket.close();
    expect(() => socket.emit("message", { data: "{}" })).not.toThrow();
    await expect(reader.read()).resolves.toEqual({ done: true, value: undefined });
  });

  it("detaches socket listeners and closes the socket on cancel", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();
    expect(socket.listenerCount("message")).toBe(1);

    await reader.cancel();

    expect(socket.closeCount).toBe(1);
    expect(socket.listenerCount("message")).toBe(0);
    expect(socket.listenerCount("close")).toBe(0);
    expect(socket.listenerCount("error")).toBe(0);
  });

  it("rejects writes after the stream is closed", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const writer = stream.writable.getWriter();

    await writer.close();

    expect(socket.closeCount).toBe(1);
    expect(socket.listenerCount("message")).toBe(0);
    await expect(
      writer.write({ jsonrpc: "2.0", id: 3, method: "ping" }),
    ).rejects.toThrow();
    expect(socket.sent).toEqual([]);
  });

  it("errors the readable side on malformed JSON", async () => {
    const socket = new FakeSocket();
    const stream = createWebSocketStream(socket);
    const reader = stream.readable.getReader();

    socket.emit("message", { data: "not-json" });

    await expect(reader.read()).rejects.toThrow("invalid ACP frame");
    expect(socket.closeCount).toBe(1);
    expect(socket.listenerCount("message")).toBe(0);
    expect(socket.listenerCount("close")).toBe(0);
  });
});
