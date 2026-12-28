import { el, list, when } from "@nemanjan00/qrp";
import { Button, Checkbox, Label } from "@nemanjan00/qrp-shadcdn";

/** Groups targets by release: one row each, one checkbox per architecture. */
const byRelease = (targets) => targets.reduce((rows, target) => {
	const row = rows.find((candidate) => candidate.release === target.release);
	if(row) {
		row.targets.push(target);
		return rows;
	}
	return rows.concat({ release: target.release, targets: [target] });
}, []);

/**
 * @param {() => object[]} targets
 * @param {{ picked: Record<string, boolean> }} choice
 */
export const TargetPicker = (targets, choice) => {
	const arches = targets().map((target) => target.arch).filter((arch, at, all) => all.indexOf(arch) === at);
	const set = (wanted) => targets().forEach((target) => {
		choice.picked[target.id] = wanted(target);
	});
	const Cell = (row, arch) => {
		const target = row.targets.find((candidate) => candidate.arch === arch);
		if(!target) {
			return el("span", { class: "text-center text-fg-quaternary" }, "–");
		}
		return el("span", { class: "flex justify-center" }, Checkbox({ checked: [choice.picked, target.id], "aria-label": target.id }));
	};
	const columns = { "grid-template-columns": "minmax(0,1fr) repeat(" + arches.length + ", 4.5rem)" };
	return el("div", { class: "flex flex-col gap-3" },
		el("div", { class: "overflow-hidden rounded-lg border" },
			el("div", { class: "grid h-8 items-center border-b bg-level-1 px-3 text-xs text-fg-tertiary", style: columns },
				el("span", {}, "Release"), ...arches.map((arch) => el("span", { class: "text-center" }, arch))),
			list(() => byRelease(targets()), (row) => row.release, (row) => el("div", { class: "grid h-8 items-center px-3 hover:bg-secondary", style: columns },
				Label({ class: "font-normal" }, row.release), ...arches.map((arch) => Cell(row, arch))))),
		el("div", { class: "flex items-center gap-1" },
			Button({ size: "sm", variant: "ghost", onclick: () => set((target) => target.native) }, "Native only"),
			Button({ size: "sm", variant: "ghost", onclick: () => set(() => true) }, "All"),
			Button({ size: "sm", variant: "ghost", onclick: () => set(() => false) }, "None"),
			when(() => targets().some((target) => target.emulated && choice.picked[target.id]),
				() => el("span", { class: "ml-auto text-xs text-fg-tertiary" }, "Includes slow, emulated builds"))));
};
