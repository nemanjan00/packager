import { describe, expect, it } from "vitest";
import { textDiff } from "../index.js";

const kinds = (before, after) => textDiff(before, after).map((line) => line.kind + ":" + line.text);

describe("textDiff", () => {
	it("marks changed lines", () => {
		expect(kinds("a\nb\nc\n", "a\nx\nc\n")).toEqual(["same:a", "remove:b", "add:x", "same:c"]);
	});

	it("treats an empty side as nothing", () => {
		expect(kinds("", "a\n")).toEqual(["add:a"]);
		expect(kinds("a\n", "")).toEqual(["remove:a"]);
	});

	it("folds distant unchanged lines", () => {
		const text = Array.from({ length: 20 }, (_, n) => "l" + n).join("\n");
		const diff = textDiff(text, text + "\nnew");
		expect(diff.map((line) => line.kind)).toEqual(["skip", "same", "same", "same", "add"]);
	});
});
