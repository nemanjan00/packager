import { el, state } from "@nemanjan00/qrp";
import {
	Button, Card, CardContent, CardDescription, CardHeader, CardTitle, Field, FieldDescription, FieldError, FieldLabel, Input
} from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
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
	return el("main", { class: "grid min-h-svh place-items-center p-4" },
		Card({ class: "w-full max-w-sm" },
			CardHeader(CardTitle("packager"), CardDescription("Sign in with the admin token")),
			CardContent(el("form", { class: "flex flex-col gap-4", onsubmit },
				Field(
					FieldLabel({ for: "token" }, "Token"),
					Input({ id: "token", type: "password", autocomplete: "current-password", autofocus: true, required: true, bind: [form, "token"] }),
					FieldDescription("Printed on first start and stored in the data directory"),
					FieldError(() => form.error)),
				Button({ type: "submit", disabled: () => form.busy }, "Sign in")))));
};
