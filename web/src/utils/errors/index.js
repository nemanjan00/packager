import { toast } from "@nemanjan00/qrp-shadcdn";

/** Text for anything a request can reject with. */
export const errorText = (error) => {
	if(error && error.data && error.data.error) {
		return error.data.error;
	}
	if(error && error.status) {
		return "The server answered " + error.status;
	}
	return (error && error.message) || "The server cannot be reached";
};

export const showError = (error) => {
	toast.error("That did not work", { description: errorText(error) });
};
