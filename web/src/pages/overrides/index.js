import { el, state, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import { Button, toast } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { CodeEditor } from "@/components/code-editor/index.js";
import { Icons } from "@/components/icons/index.js";
import { Column, Heading, Loaded, Page } from "@/components/page/index.js";
import { showError } from "@/utils/errors/index.js";

const Editor = (data) => {
	const draft = state({ base: data.data.text, text: data.data.text, busy: false });
	const dirty = () => draft.text !== draft.base;
	const save = () => {
		const text = draft.text;
		draft.busy = true;
		api.saveOverrides(draft.base, text)
			.then(() => {
				draft.base = text;
				toast.success("Saved");
			})
			.catch(showError)
			.finally(() => {
				draft.busy = false;
			});
	};
	return el("div", { class: "overflow-hidden rounded-xl border bg-level-1" },
		el("div", { class: "flex h-10 items-center gap-2 border-b px-3" },
			el("span", { class: "font-mono text-xs text-fg-tertiary" }, "overrides.yaml"),
			when(dirty, () => el("span", { class: "size-1.5 rounded-full bg-state-warning", title: "Unsaved changes" })),
			Button({ size: "sm", variant: "secondary", class: "ml-auto", disabled: () => !dirty() || draft.busy, onclick: save }, "Save")),
		CodeEditor({ bind: [draft, "text"], label: "Overrides", class: "h-[55vh] rounded-none border-0 bg-transparent shadow-none focus-visible:ring-0 dark:bg-transparent" }));
};

export const OverridesPage = () => {
	const data = resource(api.getOverrides);
	return Page({ icon: Icons.Shuffle, crumbs: [{ label: "Overrides" }] }, Loaded(data, () => Column(
		Heading({ title: "Overrides", subtitle: "Which package to use when a lookup is ambiguous or wrong. Shared by all packages; derived distros inherit." }),
		Editor(data))));
};
