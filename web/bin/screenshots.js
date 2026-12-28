// Walks through the app in a real browser, reports errors, and saves screenshots.
// usage: PACKAGER_TOKEN=... node bin/screenshots.js http://127.0.0.1:8080 ../docs/screenshots
import { existsSync, mkdirSync } from "node:fs";
import { chromium } from "playwright-core";

const BASE = process.argv[2] || "http://127.0.0.1:8080";
const OUT = process.argv[3] || "../docs/screenshots";
const TOKEN = process.env.PACKAGER_TOKEN || "";
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const BROWSERS = ["/usr/bin/chromium", "/usr/bin/google-chrome-stable", "/usr/bin/google-chrome"];

const problems = [];

const settle = (page) => page.waitForLoadState("load").then(() => page.waitForTimeout(900));

/** Checks the page for sideways scrolling and breakage, then takes a picture. */
const shoot = (page, name) => settle(page)
	.then(() => page.evaluate(() => ({
		wide: document.documentElement.scrollWidth - document.documentElement.clientWidth,
		// Logs may contain anything; everything else is ours.
		text: Array.from(document.querySelectorAll("h1, header, th, td, label, button, nav")).map((node) => node.innerText).join("\n")
	})))
	.then((seen) => {
		if(seen.wide > 1) {
			problems.push(name + ": scrolls sideways by " + seen.wide + "px");
		}
		if(/=>|\[object |undefined|NaN|\[qrp /.test(seen.text)) {
			problems.push(name + ": shows raw code or missing values");
		}
		return page.screenshot({ path: OUT + "/" + name + ".png" });
	})
	.then(() => console.log("shot", name));

const inOrder = (steps) => steps.reduce((before, step) => before.then(step), Promise.resolve());

const watch = (page) => {
	page.on("console", (message) => {
		if(["error", "warning"].includes(message.type())) {
			problems.push("console " + message.type() + " on " + page.url() + ": " + message.text());
		}
	});
	page.on("response", (response) => {
		if(response.status() >= 400) {
			problems.push("HTTP " + response.status() + " for " + response.url());
		}
	});
	page.on("pageerror", (error) => problems.push("exception on " + page.url() + ": " + error.message));
};

mkdirSync(OUT, { recursive: true });
chromium.launch({ executablePath: process.env.CHROME || BROWSERS.find(existsSync) }).then((browser) => {
	return browser.newContext({ viewport: DESKTOP }).then((context) => context.newPage()).then((page) => {
		const go = (path) => () => page.goto(BASE + path);
		const get = (path) => page.evaluate((url) => fetch("/api" + url).then((response) => response.json()), path);
		watch(page);
		return inOrder([
			go("/"), () => shoot(page, "catalog"),
			() => page.click("text=Command-line JSON"), () => shoot(page, "catalog-package"),
			() => page.click("nav >> text=Setup"), () => shoot(page, "setup"),
			go("/admin"), () => shoot(page, "login"),
			() => page.fill("#token", TOKEN), () => page.click("button[type=submit]"),
			() => shoot(page, "packages"),
			() => page.keyboard.press("Control+k"), () => shoot(page, "command-menu"),
			() => page.keyboard.press("Escape"),
			() => page.goto(BASE + "/admin/packages/jq"), () => shoot(page, "package"),
			() => page.click("button:has-text('Build')"), () => shoot(page, "build-dialog"),
			() => page.keyboard.press("Escape"),
			() => page.click("role=tab[name=History]"), () => page.click("details summary"), () => shoot(page, "history"),
			go("/admin/builds"), () => shoot(page, "builds"),
			() => get("/builds").then((builds) => {
				const best = builds.find((build) => build.status === "passed" && !build.session) || builds[0];
				const broken = builds.find((build) => build.status === "failed");
				return inOrder([
					() => page.goto(BASE + "/admin/builds/" + best.id), () => shoot(page, "build"),
					() => broken && page.goto(BASE + "/admin/builds/" + broken.id), () => broken && shoot(page, "build-failed")
				]);
			}),
			go("/admin/tuning"), () => shoot(page, "tuning"),
			() => get("/sessions").then((sessions) => {
				const best = sessions.find((session) => session.status === "applied") || sessions[0];
				return best && page.goto(BASE + "/admin/tuning/" + best.id).then(() => shoot(page, "tuning-session"));
			}),
			go("/admin/repos"), () => shoot(page, "repositories"),
			() => page.click("text=debian-13"), () => page.click("role=tab[name='Used by']"),
			() => page.locator("[data-dependencies]").scrollIntoViewIfNeeded(), () => shoot(page, "dependencies"),
			go("/admin/names"), () => shoot(page, "names"),
			go("/admin/overrides"), () => shoot(page, "overrides"),
			() => page.click("role=button[name='Light or dark']"),
			go("/admin"), () => shoot(page, "packages-light"),
			go("/packages/htop"), () => shoot(page, "catalog-package-light"),
			() => page.click("role=button[name='Light or dark']"),
			() => page.setViewportSize(PHONE),
			go("/"), () => shoot(page, "phone-catalog"),
			go("/admin"), () => shoot(page, "phone-packages"),
			() => get("/builds").then((builds) => page.goto(BASE + "/admin/builds/" + builds[0].id)), () => shoot(page, "phone-build")
		]);
	}).finally(() => browser.close());
}).then(() => {
	problems.forEach((problem) => console.log("PROBLEM", problem));
	process.exitCode = problems.length > 0 ? 1 : 0;
}).catch((error) => {
	console.error(error);
	problems.forEach((problem) => console.log("PROBLEM", problem));
	process.exitCode = 1;
});
