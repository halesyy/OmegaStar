import js from "@eslint/js";
import tseslint from "typescript-eslint";
import reactHooks from "eslint-plugin-react-hooks";
import globals from "globals";

export default tseslint.config(
  { ignores: ["dist", "src-tauri"] },
  {
    files: ["**/*.{ts,tsx}"],
    extends: [js.configs.recommended, ...tseslint.configs.recommended],
    languageOptions: { globals: globals.browser },
    plugins: { "react-hooks": reactHooks },
    rules: {
      "react-hooks/rules-of-hooks": "error",
      "react-hooks/exhaustive-deps": "error",
      "@typescript-eslint/no-unused-vars": ["error", { argsIgnorePattern: "^_", varsIgnorePattern: "^_", destructuredArrayIgnorePattern: "^_", ignoreRestSiblings: true }],
      "no-restricted-syntax": ["error",
        { selector: "Property[key.name='fontSize'][value.value<11]", message: "11px (--t-xs) is the type floor." },
        { selector: "Property[key.name='fontSize'][value.value=/^([0-9]|10)(\\.[0-9]+)?px$/]", message: "11px (--t-xs) is the type floor." },
        { selector: "JSXAttribute[name.name='fontSize'] > JSXExpressionContainer > Literal[value<11]", message: "11px (--t-xs) is the type floor." },
        { selector: "JSXAttribute[name.name='fontSize'] > Literal[value=/^([0-9]|10)(\\.[0-9]+)?(px)?$/]", message: "11px (--t-xs) is the type floor." },
        { selector: "Property[key.name=/sparkle/i]", message: "No sparkles: use teach for skills grown, lines for a summary, checklist or layers for a tidy." },
      ],
    },
  },
  {
    files: ["scripts/**/*.mjs"],
    extends: [js.configs.recommended],
    languageOptions: { globals: { ...globals.node, ...globals.browser } },
  },
);
