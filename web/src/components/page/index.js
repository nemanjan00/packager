import { el, when } from "@nemanjan00/qrp";
import { poll } from "@nemanjan00/qrp/browser";
import { resource } from "@nemanjan00/qrp/resource";
import {
	Button, Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle, Skeleton
} from "@nemanjan00/qrp-shadcdn";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "@nemanjan00/qrp-shadcdn/reui/alert";
import { errorText } from "@/utils/errors/index.js";

const REFRESH = 2000;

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

/**
 * @param {{ title: any, description?: any, actions?: any[] }} header `title` can be a list of parts
 */
export const Page = (header, ...children) => {
	return el("div", { class: "flex min-w-0 flex-col gap-6 p-4 md:p-6" },
		el("header", { class: "flex flex-wrap items-start justify-between gap-3" },
			el("div", { class: "flex min-w-0 flex-col gap-0.5" },
				el("h1", { class: "flex flex-wrap items-center gap-2 text-xl font-semibold tracking-tight" }, ...[].concat(header.title)),
				header.description ? el("p", { class: "text-sm text-muted-foreground" }, header.description) : null),
			el("div", { class: "flex flex-wrap items-center gap-2" }, ...(header.actions || []))),
		...children);
};

export const Loading = () => {
	return el("div", { class: "flex flex-col gap-3", role: "status", "aria-label": "Loading" },
		Skeleton({ class: "h-9 w-full" }), Skeleton({ class: "h-9 w-full" }), Skeleton({ class: "h-9 w-2/3" }));
};

/** Shows a resource once it has data. Errors after that keep the old data on screen. */
export const Loaded = (data, render) => {
	const phase = () => {
		if(data.data) {
			return "ready";
		}
		return data.error ? "error" : "loading";
	};
	return el("div", { class: "flex min-w-0 flex-col gap-6" }, when(phase, (now) => {
		if(now === "ready") {
			return render();
		}
		if(now === "loading") {
			return Loading();
		}
		return Alert({ variant: "destructive" },
			AlertTitle("Could not load this page"),
			AlertDescription(() => errorText(data.error)),
			AlertAction(Button({ size: "sm", variant: "outline", onclick: () => data.reload() }, "Retry")));
	}));
};

/** @param {{ title: string, description: string, action?: Node }} content */
export const Nothing = (content) => {
	return Empty(EmptyHeader(EmptyTitle(content.title), EmptyDescription(content.description)),
		content.action ? EmptyContent(content.action) : null);
};
