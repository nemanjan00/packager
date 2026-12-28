import { derive, el, state, when } from "@nemanjan00/qrp";
import { persisted } from "@nemanjan00/qrp/browser";
import { CommandLine } from "@/components/command-line/index.js";
import { Segments } from "@/components/segments/index.js";

const Step = (number, title, ...children) => el("div", { class: "flex min-w-0 gap-3" },
	el("span", { class: "flex size-5 shrink-0 items-center justify-center rounded-full border text-2xs font-medium text-fg-tertiary" }, number),
	el("div", { class: "flex min-w-0 flex-1 flex-col gap-2" }, el("h3", { class: "font-medium" }, title), ...children));

/**
 * The commands for one release at a time. The choice is remembered between visits.
 * @param {{ release: string, label: string, setup: string, install?: string }[]} releases
 */
export const InstallGuide = (releases) => {
	const saved = persisted("packager-release", { release: "" });
	const view = state({ release: (releases.find((item) => item.release === saved.release) || releases[0]).release });
	const current = derive(() => releases.find((item) => item.release === view.release));
	return el("div", { class: "flex min-w-0 flex-col gap-5" },
		el("div", { class: "overflow-x-auto" }, Segments([view, "release"], releases.map((item) => ({ value: item.release, label: item.label })))),
		when(() => view.release, (release) => {
			saved.release = release;
			const item = current.value;
			return el("div", { class: "flex min-w-0 flex-col gap-5" },
				Step(1, "Add the repository, once per machine", CommandLine(item.setup.trim())),
				item.install ? Step(2, "Install", CommandLine(item.install)) : null);
		}));
};
