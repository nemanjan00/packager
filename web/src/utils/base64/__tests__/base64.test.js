import { describe, expect, it } from "vitest";
import { decodeText, encodeBytes, encodeText } from "../index.js";

describe("base64", () => {
	it("keeps text of any length and script", () => {
		const text = "žćš → 日本\n".repeat(9000);
		expect(decodeText(encodeText(text))).toBe(text);
	});

	it("recognises binary content", () => {
		expect(decodeText(encodeBytes(new Uint8Array([1, 0, 2])))).toBe(null);
		expect(decodeText(encodeBytes(new Uint8Array([0xff, 0xfe])))).toBe(null);
	});
});
