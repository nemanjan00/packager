import { describe, expect, it } from "vitest";
import { parseBlocks, parseInline } from "../index.js";

describe("markdown", () => {
	it("finds lists, headings and paragraphs", () => {
		expect(parseBlocks("## What\nOne\ntwo\n- a\n- b\n\n1. c")).toEqual([
			{ kind: "heading", lines: ["What"] },
			{ kind: "text", lines: ["One", "two"] },
			{ kind: "list", lines: ["a", "b"] },
			{ kind: "list", lines: ["c"] }
		]);
	});

	it("finds code and bold, and leaves the rest alone", () => {
		expect(parseInline("use `--a` **now** 2 * 3 * 4 `")).toEqual([
			{ kind: "text", text: "use " }, { kind: "code", text: "--a" }, { kind: "text", text: " " },
			{ kind: "strong", text: "now" }, { kind: "text", text: " 2 * 3 * 4 `" }
		]);
		expect(parseInline("<b>x</b>")).toEqual([{ kind: "text", text: "<b>x</b>" }]);
	});
});
