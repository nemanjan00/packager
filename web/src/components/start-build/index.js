import { el, navigate, state, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import {
	Button, Checkbox, Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger, Label
} from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { Loaded } from "@/components/page/index.js";
import { PublishReview } from "@/components/publish-review/index.js";
import { TargetPicker } from "@/components/target-picker/index.js";
import { showError } from "@/utils/errors/index.js";

const Form = (name, view) => {
	const choice = state({ picked: {}, publish: false, busy: false });
	const targets = resource(() => api.getTargets().then((all) => {
		all.forEach((target) => {
			choice.picked[target.id] = target.native;
		});
		return all;
	}));
	const picked = () => Object.keys(choice.picked).filter((id) => choice.picked[id]);
	const start = () => {
		choice.busy = true;
		api.startBuild({ package: name, targets: picked(), publish: choice.publish })
			.then((build) => {
				view.open = false;
				navigate("/admin/builds/" + build.id);
			})
			.catch(showError)
			.finally(() => {
				choice.busy = false;
			});
	};
	return el("div", { class: "flex min-w-0 flex-col gap-4" },
		Loaded(targets, () => TargetPicker(() => targets.data, choice)),
		when(() => choice.publish, () => {
			const review = resource(() => api.getReview(name));
			return Loaded(review, () => PublishReview(review.data));
		}),
		DialogFooter({ class: "items-center sm:justify-between" },
			el("div", { class: "flex items-center gap-2" },
				Checkbox({ id: "publish", checked: [choice, "publish"] }), Label({ for: "publish", class: "font-normal" }, "Publish if everything passes")),
			Button({ size: "sm", disabled: () => choice.busy || picked().length === 0, onclick: start },
				() => "Build " + picked().length + (picked().length === 1 ? " target" : " targets"))));
};

/** The Build button of a package, with the dialog to pick targets. */
export const StartBuild = (name) => {
	const view = state({ open: false });
	return Dialog({ open: [view, "open"] },
		DialogTrigger(Button({ size: "sm" }, Icons.Play(), "Build")),
		DialogContent({ class: "sm:max-w-xl" },
			DialogHeader(DialogTitle("Build " + name), DialogDescription("Uses the saved recipe.")),
			() => view.open ? Form(name, view) : null));
};
