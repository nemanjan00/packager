import routes from "../../../routes.json";

const SITE = "packager";

const lookup = (data, key) => {
	return key.split(".").reduce((value, part) => (value === null || value === undefined) ? undefined : value[part], data);
};

/** Replaces {a.b} with text from the data. src/pages.rs does the same on the server. */
export const fill = (template, data) => {
	return template.replace(/\{([^}]*)\}/g, (_, key) => {
		const value = lookup(data, key);
		return value === null || value === undefined ? "" : String(value);
	});
};

/**
 * Turns routes.json into a table for qrp's router.
 * @param {Record<string, Function>} pages one per route name
 * @param {(name: string, page: Function) => Function} wrap
 */
export const routeTable = (pages, wrap) => {
	return Object.fromEntries(Object.entries(routes).map(([name, route]) => {
		if(!pages[name]) {
			throw new Error("routes.json has " + name + ", but there is no page for it");
		}
		return [route.path, wrap(name, pages[name])];
	}));
};

/** Whether a path belongs to a route, given by name. */
export const isRoute = (name, path) => {
	const want = routes[name].path.split("/");
	const have = path.replace(/(.)\/$/, "$1").split("/");
	return want.length === have.length && want.every((part, at) => part.startsWith(":") ? have[at] !== "" : part === have[at]);
};

/**
 * Sets the document title from routes.json, as the server does for the first page.
 * @param {string} name route name
 * @param {object} data what the title mentions
 */
export const setTitle = (name, data) => {
	document.title = fill(routes[name].title, data || {}).trim() + " | " + SITE;
};
