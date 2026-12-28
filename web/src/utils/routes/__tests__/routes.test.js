import { describe, expect, it } from "vitest";
import routes from "../../../../routes.json";
import { fill, isRoute, routeTable } from "../index.js";

describe("routes", () => {
	it("fills templates like the server", () => {
		expect(fill("{a.b} and {a.n}{missing.x}", { a: { b: "<x>", n: 0 } })).toBe("<x> and 0");
	});

	it("tells which route a path belongs to", () => {
		expect(isRoute("catalogPackage", "/packages/htop")).toBe(true);
		expect(isRoute("packages", "/admin/")).toBe(true);
		expect(isRoute("catalog", "/")).toBe(true);
		expect(isRoute("catalogPackage", "/setup")).toBe(false);
		expect(isRoute("package", "/admin/builds/x")).toBe(false);
	});

	it("needs a page for every route", () => {
		expect(() => routeTable({}, () => null)).toThrow("no page");
		const pages = Object.fromEntries(Object.keys(routes).map((name) => [name, () => null]));
		expect(Object.keys(routeTable(pages, (_name, page) => page))).toContain("/packages/:name");
	});
});
