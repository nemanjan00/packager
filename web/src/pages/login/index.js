import { el, state } from "@nemanjan00/qrp";
import { Button, Field, FieldDescription, FieldError, FieldLabel, Input } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { errorText } from "@/utils/errors/index.js";

/** @param {() => void} onSuccess */
export const LoginPage = (onSuccess) => {
	const form = state({ token: "", error: "", busy: false });
	const onsubmit = (event) => {
		event.preventDefault();
		form.busy = true;
		form.error = "";
		api.login(form.token)
			.then(onSuccess)
			.catch((error) => {
				form.error = errorText(error);
			})
			.finally(() => {
				form.busy = false;
			});
	};
	return el("main", { class: "public-page grid min-h-svh place-items-center p-4" },
		el("form", { class: "flex w-full max-w-xs flex-col gap-5", onsubmit },
			el("span", { class: "flex size-9 items-center justify-center rounded-lg bg-primary text-primary-foreground" }, Icons.Boxes({ class: "size-5" })),
			el("h1", { class: "text-lg font-semibold" }, "Sign in to packager"),
			Field(
				FieldLabel({ for: "token" }, "Admin token"),
				Input({ id: "token", type: "password", autocomplete: "current-password", autofocus: true, required: true, bind: [form, "token"] }),
				FieldDescription("Printed on first start and kept in the data directory"),
				FieldError(() => form.error)),
			Button({ type: "submit", size: "sm", disabled: () => form.busy }, "Sign in")));
};
