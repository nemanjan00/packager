import { el, list, when } from "@nemanjan00/qrp";
import { Button, Checkbox, Label } from "@nemanjan00/qrp-shadcdn";

/** Groups targets by release: one row each, one checkbox per architecture. */
const byRelease = (targets) => {
	return targets.reduce((rows, target) => {
		const row = rows.find((candidate) => candidate.release === target.release);
		if(row) {
			row.targets.push(target);
			return rows;
		}
		return rows.concat({ release: target.release, targets: [target] });
	}, []);
};

/**
 * @param {() => object[]} targets
 * @param {{ picked: Record<string, boolean> }} choice
 */
export const TargetPicker = (targets, choice) => {
	const set = (wanted) => {
		targets().forEach((target) => {
			choice.picked[target.id] = wanted(target);
		});
	};
	const Arch = (target) => {
		const id = "target-" + target.id;
		return el("div", { class: "flex items-center gap-2" },
			Checkbox({ id, checked: [choice.picked, target.id] }),
			Label({ for: id, class: "font-normal" }, target.arch));
	};
	return el("div", { class: "flex flex-col gap-3" },
		el("div", { class: "flex flex-wrap gap-2" },
			Button({ size: "xs", variant: "outline", onclick: () => set((target) => target.native) }, "Native only"),
			Button({ size: "xs", variant: "outline", onclick: () => set(() => true) }, "All"),
			Button({ size: "xs", variant: "ghost", onclick: () => set(() => false) }, "None")),
		el("div", { class: "grid gap-2" }, list(() => byRelease(targets()), (row) => row.release, (row) => {
			return el("div", { class: "grid grid-cols-[7rem_1fr] items-center gap-2 text-sm" },
				el("span", { class: "font-medium" }, row.release),
				el("div", { class: "flex flex-wrap gap-4" }, ...row.targets.map(Arch)));
		})),
		when(() => targets().some((target) => !target.native && choice.picked[target.id]), () => el("p", {
			class: "text-xs text-muted-foreground"
		}, "Foreign architectures are emulated, which is slow.")));
};
