import { el, when } from "@nemanjan00/qrp";
import { poll } from "@nemanjan00/qrp/browser";
import { resource } from "@nemanjan00/qrp/resource";
import { Button, SidebarTrigger } from "@nemanjan00/qrp-shadcdn";
import { Icons } from "@/components/icons/index.js";
import { errorText } from "@/utils/errors/index.js";

const REFRESH = 2000;
const PLACEHOLDERS = [42, 61, 35, 54, 48, 38];

/** Loads data and keeps it fresh while the tab is visible. */
export const live = (load, interval = REFRESH) => {
	const data = resource(load);
	poll(() => {
		if(!data.loading) {
			data.reload();
		}
	}, interval);
	return data;
};

const Crumb = (crumb, last) => {
	if(crumb.href) {
		return el("a", { href: crumb.href, class: "shrink-0 text-fg-tertiary hover:text-foreground" }, crumb.label);
	}
	return el(last ? "h1" : "span", { class: "min-w-0 truncate font-medium" }, crumb.label);
};

/**
 * A page: a 44px bar with the path and actions, an optional filter bar, the body, and an
 * optional panel with properties on the right.
 * @param {{ icon: Function, crumbs: { label: any, href?: string }[], actions?: any[], filters?: any, panel?: any }} layout
 */
export const Page = (layout, ...children) => {
	const crumbs = layout.crumbs.flatMap((crumb, at) => [
		at > 0 ? Icons.ChevronRight({ class: "size-3.5 shrink-0 text-fg-quaternary" }) : null,
		Crumb(crumb, at === layout.crumbs.length - 1)
	]);
	return el("div", { class: "flex h-svh min-h-0 min-w-0 flex-col" },
		el("header", { class: "flex h-11 shrink-0 items-center gap-2 border-b px-4" },
			SidebarTrigger({ class: "-ml-1 md:hidden" }),
			layout.icon({ class: "size-4 shrink-0 text-fg-tertiary" }),
			...crumbs,
			el("div", { class: "ml-auto flex shrink-0 items-center gap-1.5" }, ...(layout.actions || []))),
		layout.filters ? el("div", { class: "flex min-h-10 shrink-0 flex-wrap items-center gap-2 border-b px-4 py-1.5" }, layout.filters) : null,
		el("div", { class: "flex min-h-0 flex-1 flex-col overflow-auto lg:flex-row lg:overflow-hidden" },
			el("div", { class: "min-w-0 flex-1 lg:overflow-auto" }, ...children),
			layout.panel ? el("aside", {
				class: "shrink-0 border-t bg-level-1 lg:w-75 lg:overflow-auto lg:border-t-0 lg:border-l", "aria-label": "Properties"
			}, layout.panel) : null));
};

/** The reading column of a detail page. */
export const Column = (...children) => el("div", { class: "mx-auto flex w-full max-w-4xl min-w-0 flex-col gap-6 px-4 py-6 md:px-8" }, ...children);

/** @param {{ title: any, subtitle?: any, above?: any }} text */
export const Heading = (text) => el("div", { class: "flex min-w-0 flex-col gap-1" },
	text.above ? el("div", { class: "flex items-center gap-2 text-xs text-fg-tertiary" }, text.above) : null,
	el("h2", { class: "text-2xl font-semibold" }, text.title),
	text.subtitle ? el("p", { class: "text-base text-fg-tertiary" }, text.subtitle) : null);

export const Section = (title, ...children) => el("section", { class: "flex min-w-0 flex-col gap-2" },
	el("h3", { class: "text-xs font-medium text-fg-tertiary" }, title), ...children);

export const Loading = () => el("div", { class: "flex flex-col", role: "status", "aria-label": "Loading" },
	...PLACEHOLDERS.map((width) => el("div", { class: "flex h-9 items-center gap-3 px-6" },
		el("div", { class: "size-3.5 rounded-full bg-level-3" }),
		el("div", { class: "h-3 rounded bg-level-3", style: { width: width + "%" } }))));

/**
 * One line and one action, no picture.
 * @param {string} text
 * @param {Node} [action]
 */
export const Nothing = (text, action) => el("div", { class: "flex flex-col items-center gap-3 px-4 py-16 text-center" },
	el("p", { class: "text-fg-tertiary" }, text), action || null);

/** Shows a resource once it has data. Errors after that keep the old data on screen. */
export const Loaded = (data, render) => {
	const phase = () => {
		if(data.data) {
			return "ready";
		}
		return data.error ? "error" : "loading";
	};
	return el("div", { class: "contents" }, when(phase, (now) => {
		if(now === "ready") {
			return render();
		}
		if(now === "loading") {
			return Loading();
		}
		return el("div", { class: "flex flex-col items-center gap-3 py-16", role: "status" },
			el("p", { class: "text-fg-tertiary" }, () => "Could not load this: " + errorText(data.error)),
			Button({ size: "sm", variant: "outline", onclick: () => data.reload() }, "Try again"));
	}));
};
