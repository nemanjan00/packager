import { state } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import { Button, Card, CardAction, CardContent, CardDescription, CardHeader, CardTitle, toast } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { CodeEditor } from "@/components/code-editor/index.js";
import { Loaded, Page } from "@/components/page/index.js";
import { showError } from "@/utils/errors/index.js";

const Editor = (data) => {
	const draft = state({ base: data.data.text, text: data.data.text, busy: false });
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
	return Card(
		CardHeader(CardTitle("overrides.yaml"), CardDescription("Scope, then capability and package. Derived distros inherit."),
			CardAction(Button({ size: "sm", disabled: () => draft.busy || draft.text === draft.base, onclick: save }, "Save"))),
		CardContent(CodeEditor({ bind: [draft, "text"], label: "Overrides", class: "h-[60vh]" })));
};

export const OverridesPage = () => {
	const data = resource(api.getOverrides);
	return Page({ title: "Overrides", description: "Which package to use when lookup is ambiguous or wrong" },
		Loaded(data, () => Editor(data)));
};
