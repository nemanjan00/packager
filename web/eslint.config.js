import js from "@eslint/js";
import globals from "globals";

export default [
	js.configs.recommended,
	{
		files: ["src/**/*.js", "bin/**/*.js"],
		languageOptions: { ecmaVersion: "latest", sourceType: "module", globals: globals.browser },
		rules: {
			indent: ["error", "tab", { SwitchCase: 1 }],
			quotes: ["error", "double", { avoidEscape: true }],
			semi: ["error", "always"],
			"no-param-reassign": "error",
			"no-trailing-spaces": "error",
			"no-var": "error",
			"prefer-const": "error",
			"no-unused-vars": ["error", { argsIgnorePattern: "^_" }]
		}
	},
	{ files: ["src/**/*.test.js", "bin/**/*.js"], languageOptions: { globals: globals.node } }
];
