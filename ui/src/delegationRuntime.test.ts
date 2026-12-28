import { describe, expect, it } from "vitest";
import {
  mapDelegationAsks,
  sameDelegatedSessions,
  sameDelegationAsks,
  sameDelegationGates,
} from "./delegationRuntime";
import type { DelegationDispatch } from "./delegation";

describe("delegation runtime value helpers (C3)", () => {
  it("maps asks through a dispatch index while preserving order and first-match semantics", () => {
    const dispatches: DelegationDispatch[] = [
      {
        dispatchId: "d1",
        taskId: "t1",
        backendId: "beta",
        threadId: "child-1",
        attempt: 1,
      },
      {
        dispatchId: "d1",
        taskId: "t1",
        backendId: "beta",
        threadId: "duplicate-should-not-win",
        attempt: 2,
      },
      {
        dispatchId: "d2",
        taskId: "t2",
        backendId: "beta",
        threadId: "child-2",
        attempt: 1,
      },
    ];
    const messages = [
      {
        messageId: "a1",
        dispatchId: "d1",
        taskId: "t1",
        kind: "ask",
        body: "first question",
      },
      {
        messageId: "a2",
        dispatchId: "d2",
        taskId: "t2",
        kind: "ask",
        body: "second question",
      },
      {
        messageId: "a3",
        dispatchId: "missing",
        taskId: "t3",
        kind: "ask",
        body: "orphan",
      },
      {
        messageId: "a4",
        kind: "ask",
        body: "no dispatch id",
      },
      {
        messageId: "w1",
        kind: "wake",
        body: "not an ask",
      },
    ];
    expect(mapDelegationAsks(messages, dispatches)).toEqual([
      {
        messageId: "a1",
        taskId: "t1",
        dispatchId: "d1",
        threadId: "child-1",
        body: "first question",
        answer: undefined,
        answeredBy: undefined,
      },
      {
        messageId: "a2",
        taskId: "t2",
        dispatchId: "d2",
        threadId: "child-2",
        body: "second question",
        answer: undefined,
        answeredBy: undefined,
      },
      {
        messageId: "a3",
        taskId: "t3",
        dispatchId: "missing",
        threadId: undefined,
        body: "orphan",
        answer: undefined,
        answeredBy: undefined,
      },
      {
        messageId: "a4",
        taskId: undefined,
        dispatchId: undefined,
        threadId: undefined,
        body: "no dispatch id",
        answer: undefined,
        answeredBy: undefined,
      },
    ]);
  });

  it("compares delegation values structurally", () => {
    expect(sameDelegatedSessions({ "beta:s": "Child" }, { "beta:s": "Child" })).toBe(true);
    expect(sameDelegatedSessions({ "beta:s": "Child" }, { "beta:s": "Other" })).toBe(false);
    expect(sameDelegatedSessions({}, { "beta:s": "Child" })).toBe(false);
    const ask = {
      messageId: "a1",
      taskId: "t1",
      dispatchId: "d1",
      threadId: "c1",
      body: "q",
      answer: undefined,
      answeredBy: undefined,
    };
    expect(sameDelegationAsks([ask], [{ ...ask }])).toBe(true);
    expect(sameDelegationAsks([ask], [{ ...ask, body: "q2" }])).toBe(false);
    expect(sameDelegationAsks([ask], [])).toBe(false);
    const gate = {
      gateId: "g1",
      taskId: "t1",
      question: "Deploy?",
      options: ["yes", "no"],
      resolution: undefined,
      answeredBy: undefined,
      revision: 1,
    };
    expect(sameDelegationGates([gate], [{ ...gate, options: ["yes", "no"] }])).toBe(true);
    expect(sameDelegationGates([gate], [{ ...gate, options: ["yes"] }])).toBe(false);
    expect(sameDelegationGates([gate], [{ ...gate, resolution: "yes" }])).toBe(false);
  });
});
