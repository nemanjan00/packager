const KINDS = [
	{ key: "runtime", label: "Needs" },
	{ key: "recommends", label: "Recommends" },
	{ key: "suggests", label: "Suggests" },
	{ key: "build", label: "Built with" }
];

const USES = { runtime: "needs it", recommends: "recommends it", suggests: "suggests it", build: "built with it" };

export const ROOT = "root";

const byName = (a, b) => a.name.localeCompare(b.name);

/**
 * Flat node table for the tree: package, then kind, then dependency.
 * @returns {Record<string, { name: string, detail?: string, children?: string[] }>}
 */
export const needsTree = (packages) => {
	const nodes = { [ROOT]: { name: "", children: packages.map((item) => item.name) } };
	packages.forEach((item) => {
		const kinds = KINDS.filter((kind) => item[kind.key].length > 0);
		nodes[item.name] = { name: item.name, detail: item.version, children: kinds.map((kind) => item.name + "/" + kind.key) };
		kinds.forEach((kind) => {
			const id = item.name + "/" + kind.key;
			const list = [...item[kind.key]].sort(byName);
			nodes[id] = { name: kind.label, detail: String(list.length), children: list.map((entry) => id + "/" + entry.name) };
			list.forEach((entry) => {
				nodes[id + "/" + entry.name] = { name: entry.name, detail: entry.detail };
			});
		});
	});
	return nodes;
};

/** The other way round: dependency, then the packages that use it. Most used first. */
export const usedByTree = (packages) => {
	const users = {};
	packages.forEach((item) => KINDS.forEach((kind) => item[kind.key].forEach((entry) => {
		users[entry.name] = users[entry.name] || {};
		users[entry.name][item.name] = [...(users[entry.name][item.name] || []), USES[kind.key]];
	})));
	const count = (name) => Object.keys(users[name]).length;
	const names = Object.keys(users).sort((a, b) => count(b) - count(a) || a.localeCompare(b));
	const nodes = { [ROOT]: { name: "", children: names.map((name) => "dep:" + name) } };
	names.forEach((name) => {
		const packageNames = Object.keys(users[name]).sort();
		nodes["dep:" + name] = {
			name, detail: count(name) + (count(name) === 1 ? " package" : " packages"),
			children: packageNames.map((user) => "dep:" + name + "/" + user)
		};
		packageNames.forEach((user) => {
			nodes["dep:" + name + "/" + user] = { name: user, detail: users[name][user].join(", ") };
		});
	});
	return nodes;
};
