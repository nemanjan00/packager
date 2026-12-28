import { el, list, state, when } from "@nemanjan00/qrp";
import { bytes } from "@nemanjan00/qrp/format";
import { Button, confirmDialog, promptDialog, toast } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { CodeEditor } from "@/components/code-editor/index.js";
import { Icons } from "@/components/icons/index.js";
import { Nothing } from "@/components/page/index.js";
import { decodeBytes, decodeText, encodeBytes, encodeText } from "@/utils/base64/index.js";
import { showError } from "@/utils/errors/index.js";

const NAME = /^[A-Za-z0-9][A-Za-z0-9._+-]*$/;

/** Patches, desktop files, icons and the like, kept next to a package's manifest. */
export const FileList = (name, data) => {
	const editor = state({ file: "", text: "", saved: "" });
	const files = () => Object.entries(data.data.files).map(([file, content]) => ({ file, content }));

	const save = (file, content) => api.saveFile(name, file, content).then(() => data.reload());
	const open = (file, text) => {
		editor.file = file;
		editor.text = text;
		editor.saved = text;
	};
	const create = () => {
		promptDialog({
			title: "New file",
			fields: { file: { label: "File name", placeholder: "fix-build.patch", required: true } },
			validate: (values) => NAME.test(values.file) ? null : { file: "Use letters, digits and . _ + -" },
			submitText: "Create"
		}).then((values) => {
			if(values) {
				open(values.file, "");
			}
		});
	};
	const upload = (event) => {
		const input = event.currentTarget;
		const chosen = Array.from(input.files);
		Promise.all(chosen.map((file) => file.arrayBuffer().then((buffer) => save(file.name, encodeBytes(new Uint8Array(buffer))))))
			.then(() => toast.success("Uploaded"))
			.catch(showError)
			.finally(() => {
				input.value = "";
			});
	};
	const store = () => {
		const text = editor.text;
		save(editor.file, encodeText(text)).then(() => {
			editor.saved = text;
			toast.success("Saved");
		}).catch(showError);
	};
	const remove = (file) => {
		confirmDialog({ title: "Delete " + file + "?", description: "Builds fail while the manifest still mentions it.", confirmText: "Delete", destructive: true })
			.then((yes) => {
				if(!yes) {
					return null;
				}
				return api.deleteFile(name, file).then(() => {
					if(editor.file === file) {
						open("", "");
					}
					return data.reload();
				});
			})
			.catch(showError);
	};

	const picker = el("input", { type: "file", multiple: true, class: "hidden", onchange: upload, "aria-label": "Files to upload" });
	const Row = (entry) => el("div", { class: "flex h-9 items-center gap-3 border-b px-3 last:border-b-0" },
		Icons.File({ class: "size-4 shrink-0 text-fg-tertiary" }),
		el("span", { class: "truncate font-mono text-xs text-fg-secondary" }, entry.file),
		el("span", { class: "ml-auto shrink-0 text-xs text-fg-quaternary" }, () => bytes(decodeBytes(entry.content).length)),
		when(() => decodeText(entry.content) !== null, () => Button({ size: "sm", variant: "ghost", onclick: () => open(entry.file, decodeText(entry.content)) }, "Edit")),
		Button({ size: "icon-sm", variant: "ghost", class: "text-fg-tertiary", "aria-label": "Delete " + entry.file, onclick: () => remove(entry.file) }, Icons.Trash2()));

	return el("div", { class: "flex flex-col gap-4" },
		el("div", { class: "flex items-center gap-1.5" },
			el("p", { class: "text-fg-tertiary" }, "Patches, desktop entries, icons. Used when the recipe lists them."),
			el("span", { class: "ml-auto flex shrink-0 gap-1.5" }, picker,
				Button({ size: "sm", variant: "outline", onclick: create }, Icons.Plus(), "New file"),
				Button({ size: "sm", variant: "outline", onclick: () => picker.click() }, Icons.Upload(), "Upload"))),
		el("div", { class: "overflow-hidden rounded-xl border" }, list(files, (entry) => entry.file, Row),
			when(() => files().length === 0, () => Nothing("No extra files"))),
		when(() => editor.file, (file) => el("div", { class: "overflow-hidden rounded-xl border bg-level-1" },
			el("div", { class: "flex h-10 items-center gap-2 border-b px-3" },
				el("span", { class: "font-mono text-xs text-fg-tertiary" }, file),
				el("span", { class: "ml-auto flex gap-1" },
					Button({ size: "sm", variant: "ghost", onclick: () => open("", "") }, "Close"),
					Button({ size: "sm", variant: "secondary", disabled: () => editor.text === editor.saved, onclick: store }, "Save"))),
			CodeEditor({ bind: [editor, "text"], label: file, class: "rounded-none border-0 bg-transparent shadow-none focus-visible:ring-0 dark:bg-transparent" }))));
};
