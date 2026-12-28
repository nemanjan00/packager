import { el, list } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import {
	Card, CardContent, CardDescription, CardHeader, CardTitle, Tabs, TabsContent, TabsList, TabsTrigger
} from "@nemanjan00/qrp-shadcdn";
import {
	Tree, TreeItem, TreeItemLabel, createTree, hotkeysCoreFeature, syncDataLoaderFeature
} from "@nemanjan00/qrp-shadcdn/reui/tree";
import api from "@/services/api/index.js";
import { Loaded } from "@/components/page/index.js";
import { ROOT, needsTree, usedByTree } from "@/utils/dependency-nodes/index.js";

const INDENT = 20;

/**
 * @param {ReturnType<typeof needsTree>} nodes
 * @param {string[]} expandedItems ids that start open
 */
const NodeTree = (nodes, expandedItems) => {
	const tree = createTree({
		rootItemId: ROOT,
		indent: INDENT,
		initialState: { expandedItems },
		getItemName: (item) => item.getItemData().name,
		isItemFolder: (item) => Boolean(item.getItemData().children),
		dataLoader: { getItem: (id) => nodes[id], getChildren: (id) => nodes[id].children || [] },
		features: [syncDataLoaderFeature, hotkeysCoreFeature]
	});
	const Row = (item) => {
		const node = item.getItemData();
		return TreeItem({ item }, TreeItemLabel({},
			el("span", { class: "font-medium" }, node.name),
			node.detail ? el("span", { class: "ml-2 text-xs text-muted-foreground" }, node.detail) : null));
	};
	return Tree({ tree, indent: INDENT }, list(() => tree.getItems(), (item) => item.getId(), Row));
};

/** What the packages of a repository need, and what needs each dependency. */
export const DependencyTree = (release) => {
	const data = resource(() => api.getDependencies(release));
	return Card({ class: "xl:col-span-2", "data-dependencies": release },
		CardHeader(CardTitle("Dependencies"), CardDescription("Direct dependencies, as recorded by the published builds")),
		CardContent(Loaded(data, () => {
			const needs = needsTree(data.data.packages);
			const usedBy = usedByTree(data.data.packages);
			const first = data.data.packages.slice(0, 1).map((item) => item.name);
			return Tabs({ defaultValue: "needs" },
				TabsList(TabsTrigger({ value: "needs" }, "Needs"), TabsTrigger({ value: "used-by" }, "Used by")),
				TabsContent({ value: "needs" }, NodeTree(needs, first.concat(first.map((name) => name + "/runtime")))),
				TabsContent({ value: "used-by" }, NodeTree(usedBy, usedBy[ROOT].children.slice(0, 3))));
		})));
};
