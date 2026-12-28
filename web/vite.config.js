import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import tailwindcss from "@tailwindcss/vite";

const SERVICE = "http://127.0.0.1:8080";

export default defineConfig({
	plugins: [tailwindcss()],
	resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
	server: { proxy: { "/api": SERVICE, "/repo": SERVICE, "/key.asc": SERVICE } }
});
