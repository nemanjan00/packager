const EMPTY = { signed_in: false, answers: {} };

/** Reads what the server embedded in the page. The dev server embeds nothing. */
export const readPrefill = () => {
	const block = document.getElementById("prefill");
	return block ? { ...EMPTY, ...JSON.parse(block.textContent) } : EMPTY;
};
