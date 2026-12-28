import { describe, expect, it } from "vitest";
import { groupByDay } from "../index.js";

const at = (hours, status = "passed") => ({ status, created: new Date(2026, 11, 28, hours).toISOString() });

describe("groupByDay", () => {
	it("puts running work first and drops empty groups", () => {
		const groups = groupByDay([at(11, "running"), at(10), at(-3), at(-60)], new Date(2026, 11, 28, 12));
		expect(groups.map((group) => [group.title, group.items.length])).toEqual([["In progress", 1], ["Today", 1], ["Yesterday", 1], ["Earlier", 1]]);
		expect(groupByDay([at(10)], new Date(2026, 11, 28, 12)).length).toBe(1);
	});
});
