const CHUNK = 0x8000;

export const encodeBytes = (bytes) => {
	const parts = Array.from({ length: Math.ceil(bytes.length / CHUNK) }, (_, at) => {
		return String.fromCharCode(...bytes.subarray(at * CHUNK, (at + 1) * CHUNK));
	});
	return btoa(parts.join(""));
};

export const encodeText = (text) => encodeBytes(new TextEncoder().encode(text));

export const decodeBytes = (base64) => Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));

/** The text, or null when the content is binary. */
export const decodeText = (base64) => {
	const bytes = decodeBytes(base64);
	if(bytes.includes(0)) {
		return null;
	}
	try {
		return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
	} catch{
		return null;
	}
};
