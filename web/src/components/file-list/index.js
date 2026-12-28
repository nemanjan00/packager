import { el, list, state, when } from "@nemanjan00/qrp";
import { bytes } from "@nemanjan00/qrp/format";
import {
	Button, Card, CardAction, CardContent, CardDescription, CardHeader, CardTitle, Table, TableBody, TableCell, TableHead,
	TableHeader, TableRow, confirmDialog, promptDialog, toast
} from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { CodeEditor } from "@/components/code-editor/index.js";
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
	const Row = (entry) => TableRow(
		TableCell({ class: "font-mono text-xs" }, entry.file),
		TableCell({ class: "tabular-nums" }, () => bytes(decodeBytes(entry.content).length)),
		TableCell(el("div", { class: "flex justify-end gap-1" },
			when(() => decodeText(entry.content) !== null, () => Button({ size: "xs", variant: "ghost", onclick: () => open(entry.file, decodeText(entry.content)) }, "Edit")),
			Button({ size: "xs", variant: "ghost", onclick: () => remove(entry.file) }, "Delete"))));

	return el("div", { class: "flex flex-col gap-4" },
		Card(
			CardHeader(CardTitle("Files"), CardDescription("Used when the manifest lists them under patches or files"),
				CardAction({ class: "flex gap-2" }, picker,
					Button({ size: "sm", variant: "outline", onclick: create }, "New file"),
					Button({ size: "sm", onclick: () => picker.click() }, "Upload"))),
			CardContent(when(() => files().length > 0, () => Table(
				TableHeader(TableRow(TableHead("Name"), TableHead("Size"), TableHead(el("span", { class: "sr-only" }, "Actions")))),
				TableBody(list(files, (entry) => entry.file, Row))),
			() => Nothing({ title: "No extra files", description: "Add patches, desktop entries or icons that upstream does not ship." })))),
		when(() => editor.file, (file) => Card(
			CardHeader(CardTitle({ class: "font-mono" }, file),
				CardAction({ class: "flex gap-2" },
					Button({ size: "sm", variant: "ghost", onclick: () => open("", "") }, "Close"),
					Button({ size: "sm", disabled: () => editor.text === editor.saved, onclick: store }, "Save"))),
			CardContent(CodeEditor({ bind: [editor, "text"], label: file })))));
};
