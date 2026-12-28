import { describe, expect, it } from "vitest";
import { pairEvents } from "../index.js";

const event = (kind, name, text) => ({ kind, name, text, time: "" });

describe("pairEvents", () => {
	it("joins calls with their results", () => {
		const steps = pairEvents([
			event("user", "", "go"), event("call", "save", "{}"), event("error", "save", "no"), event("call", "save", "{}"), event("result", "save", "ok")
		]);
		expect(steps.map((step) => [step.kind, step.output, step.failed])).toEqual([["user", undefined, undefined], ["call", "no", true], ["call", "ok", false]]);
	});

	it("keeps a running call and session errors", () => {
		const steps = pairEvents([event("call", "run_build", "{}"), event("error", "", "stopped")]);
		expect(steps.map((step) => step.kind)).toEqual(["call", "error"]);
		expect(steps[0].output).toBe(undefined);
	});
});
