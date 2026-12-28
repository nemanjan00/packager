import { navigate } from "@nemanjan00/qrp";
import { promptDialog } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { errorText } from "@/utils/errors/index.js";

const open = (session) => {
	if(session) {
		navigate("/admin/tuning/" + session.id);
	}
};

// The dialog shows an Error's message and stays open.
const readable = (error) => Promise.reject(new Error(errorText(error)));

export const askImport = () => promptDialog({
	title: "Import a package",
	description: "The agent reads the Arch Linux recipe and the source, drafts a recipe and test builds it.",
	fields: {
		name: { label: "Package name", placeholder: "jq", required: true },
		notes: { label: "Notes for the agent", placeholder: "Optional" }
	},
	submitText: "Import",
	onSubmit: (values) => api.startSession({ kind: "import", package: values.name.trim(), goal: values.notes || "" }).catch(readable)
}).then(open);

export const askTune = (name) => promptDialog({
	title: "Tune " + name,
	description: "The agent edits a draft and rebuilds until it passes.",
	fields: { goal: { label: "What should it do?", placeholder: "Make it build everywhere" } },
	submitText: "Start",
	onSubmit: (values) => api.startSession({ kind: "tune", package: name, goal: values.goal || "" }).catch(readable)
}).then(open);
