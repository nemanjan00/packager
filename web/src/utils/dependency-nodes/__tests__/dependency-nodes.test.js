import { describe, expect, it } from "vitest";
import { ROOT, needsTree, usedByTree } from "../index.js";

const pkg = (name, runtime, build) => ({ name, version: "1", runtime, build, recommends: [], suggests: [] });
const packages = [
	pkg("a", [{ name: "libc", detail: "(>= 2)" }], [{ name: "gcc", detail: "" }]),
	pkg("b", [{ name: "libc", detail: "" }], [{ name: "libc", detail: "" }])
];

describe("dependency nodes", () => {
	it("lists what packages need", () => {
		const nodes = needsTree(packages);
		expect(nodes[ROOT].children).toEqual(["a", "b"]);
		expect(nodes.a.children).toEqual(["a/runtime", "a/build"]);
		expect(nodes["a/runtime/libc"]).toEqual({ name: "libc", detail: "(>= 2)" });
	});

	it("turns the tree around, most used first", () => {
		const nodes = usedByTree(packages);
		expect(nodes[ROOT].children).toEqual(["dep:libc", "dep:gcc"]);
		expect(nodes["dep:libc"].detail).toBe("2 packages");
		expect(nodes["dep:libc/b"].detail).toBe("needs it, built with it");
	});
});
