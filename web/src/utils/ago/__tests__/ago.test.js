import { describe, expect, it } from "vitest";
import { ago, span } from "../index.js";

const now = new Date("2026-12-28T12:00:00Z");

describe("ago", () => {
	it("is short", () => {
		const cases = { "2026-12-28T11:59:30Z": "now", "2026-12-28T11:15:00Z": "45m", "2026-12-28T09:00:00Z": "3h", "2026-12-20T12:00:00Z": "8d" };
		Object.entries(cases).forEach(([time, want]) => expect(ago(time, now)).toBe(want));
		expect(ago("2026-03-05T12:00:00Z", now)).toBe("Mar 5");
	});

	it("measures lengths", () => {
		expect([400, 59400, 84000, 7500000].map(span)).toEqual(["0s", "59s", "1m 24s", "2h 5m"]);
	});
});
