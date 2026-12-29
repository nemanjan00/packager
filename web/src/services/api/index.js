import { createHttp } from "@nemanjan00/qrp/http";
import { emitter } from "@nemanjan00/qrp/events";
import { readPrefill } from "@/utils/prefill/index.js";

// Its own emitter, so failures are shown where they happen and not twice.
const client = createHttp({ baseUrl: "/api", bus: emitter() });

const prefilled = readPrefill();

/** GET, answered once from the data the server put into the page. */
const get = (url) => {
	if(url in prefilled.answers) {
		const answer = prefilled.answers[url];
		delete prefilled.answers[url];
		return Promise.resolve(answer);
	}
	return client.get(url);
};

const path = (...parts) => "/" + parts.map(encodeURIComponent).join("/");

const api = {
	/** Whether the page was requested with a valid session. */
	signedIn: () => prefilled.signed_in,

	getCatalog: () => get("/public/packages"),
	getCatalogPackage: (name) => get(path("public", "packages", name)),
	getSetup: () => get("/public/setup"),

	me: () => get("/me"),
	login: (token) => client.post("/login", { token }),
	logout: () => client.post("/logout", {}),

	getTargets: () => get("/targets"),

	getPackages: () => get("/packages"),
	getPackage: (name) => get(path("packages", name)),
	savePackage: (name, base, text) => client.put(path("packages", name), { base, text }),

	updatePackage: (name) => client.post(path("packages", name, "update"), {}),
	checkUpdates: () => client.post("/updates/check", {}),
	/** What publishing would change for users: versions per target, and risky recipe changes. */
	getReview: (name, build) => client.get(path("packages", name, "review") + (build ? "?build=" + encodeURIComponent(build) : "")),
	getHistory: (name) => client.get(path("packages", name, "history")),
	getCommit: (id) => client.get(path("commits", id)),
	/** @param {string} content base64 */
	saveFile: (name, file, content) => client.put(path("packages", name, "files", file), { content }),
	deleteFile: (name, file) => client.delete(path("packages", name, "files", file)),

	getOverrides: () => get("/overrides"),
	saveOverrides: (base, text) => client.put("/overrides", { base, text }),

	getBuilds: () => get("/builds"),
	getPackageBuilds: (name) => get("/builds?package=" + encodeURIComponent(name)),
	getBuild: (id) => get(path("builds", id)),
	/** @param {{ package: string, targets: string[], publish: boolean }} options */
	startBuild: (options) => client.post("/builds", options),
	cancelBuild: (id) => client.post(path("builds", id, "cancel"), {}),
	rerunBuild: (id, failed) => client.post(path("builds", id, "rerun"), { failed }),
	publishBuild: (id) => client.post(path("builds", id, "publish"), {}),
	logUrl: (id, target) => "/api" + path("builds", id, "logs", target),

	getSessions: () => get("/sessions"),
	getSession: (id) => get(path("sessions", id)),
	/** @param {{ kind: "tune"|"import", package: string, goal?: string, build?: string }} options */
	startSession: (options) => client.post("/sessions", options),
	sendMessage: (id, text) => client.post(path("sessions", id, "message"), { text }),
	/** @param {"stop"|"apply"|"discard"} action */
	sessionAction: (id, action) => client.post(path("sessions", id, action), {}),

	getRepos: () => get("/repos"),
	getDependencies: (release) => client.get(path("repos", release, "dependencies")),
	getKnownNames: () => get("/known"),
	recheck: () => client.post("/recheck", {})
};

export default api;
