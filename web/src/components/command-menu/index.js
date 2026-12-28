import { el, list, navigate, onDispose, state, when } from "@nemanjan00/qrp";
import {
	CommandDialog, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList, Kbd
} from "@nemanjan00/qrp-shadcdn";
import { resource } from "@nemanjan00/qrp/resource";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { StatusIcon, buildState } from "@/components/status-icon/index.js";

const RECENT = 6;

const Results = (view, sections, actions) => {
	const packages = resource(api.getPackages);
	const builds = resource(api.getBuilds);
	const go = (href) => () => {
		view.open = false;
		navigate(href);
	};
	return CommandList(
		CommandEmpty("Nothing found"),
		CommandGroup({ heading: "Packages" }, list(() => packages.data || [], (item) => item.name, (item) => CommandItem({
			value: "package " + item.name, keywords: [item.summary], onSelect: go("/admin/packages/" + item.name)
		}, Icons.Package(), item.name, el("span", { class: "truncate text-fg-quaternary" }, item.summary)))),
		CommandGroup({ heading: "Recent builds" }, list(() => (builds.data || []).slice(0, RECENT), (build) => build.id, (build) => CommandItem({
			value: "build " + build.package + " " + build.id, onSelect: go("/admin/builds/" + build.id)
		}, StatusIcon(() => buildState(build)), build.package + " " + build.version, el("span", { class: "text-fg-quaternary" }, build.reason)))),
		CommandGroup({ heading: "Go to" }, ...sections.map((section) => CommandItem({ value: "go to " + section.label, onSelect: go(section.href) }, section.icon(), section.label))),
		CommandGroup({ heading: "Actions" }, ...actions.map((action) => CommandItem({
			value: action.label,
			onSelect: () => {
				view.open = false;
				action.run();
			}
		}, action.icon(), action.label))));
};

/**
 * Jump anywhere with Ctrl+K or Cmd+K.
 * @param {{ href: string, label: string, icon: Function }[]} sections
 * @param {{ label: string, icon: Function, run: () => void }[]} actions
 */
export const CommandMenu = (sections, actions) => {
	const view = state({ open: false });
	const onkeydown = (event) => {
		if(event.key.toLowerCase() === "k" && (event.ctrlKey || event.metaKey)) {
			event.preventDefault();
			view.open = !view.open;
		}
	};
	window.addEventListener("keydown", onkeydown);
	onDispose(() => window.removeEventListener("keydown", onkeydown));
	return el("div", { class: "contents" },
		el("button", {
			type: "button", class: "flex h-7 w-full items-center gap-2 rounded-md border bg-background/40 px-2 text-fg-tertiary hover:text-fg-secondary",
			onclick: () => {
				view.open = true;
			}
		}, Icons.Search({ class: "size-3.5" }), "Search or jump to…", el("span", { class: "ml-auto flex gap-0.5" }, Kbd("Ctrl"), Kbd("K"))),
		CommandDialog({ open: [view, "open"], title: "Search", description: "Packages, builds, pages and actions" },
			CommandInput({ placeholder: "Search packages, builds and actions" }),
			when(() => view.open, () => Results(view, sections, actions))));
};
