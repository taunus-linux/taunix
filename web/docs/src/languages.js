// The languages the developer docs speak. `all` (nothing chosen yet) shows every language, each
// labelled. Adding a language: add it here, add its three CSS rules in src/css/lang.css, and use
// <Lang for="…"> in the docs.
export const LANGUAGES = [
  {id: 'rust', label: 'Rust', blurb: 'Apps with a window, the whole platform'},
  {id: 'csharp', label: 'C#', blurb: 'Service clients, Native AOT'},
  {id: 'ruby', label: 'Ruby', blurb: 'Apps with a window, service clients'},
];

export const STORAGE_KEY = 'taunus-docs-lang';

export const isLang = (id) => LANGUAGES.some((l) => l.id === id);
export const labelOf = (id) => LANGUAGES.find((l) => l.id === id)?.label ?? id;
