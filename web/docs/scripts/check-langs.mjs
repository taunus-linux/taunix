// Fails when a developer page's `langs` front matter and its sidebar classes disagree (the CSS
// hides sidebar entries by class, the notice and the docs by `langs`: they must say the same
// thing). Run by `npm run build` (prebuild).
import {readdirSync, readFileSync, statSync} from 'node:fs';
import {join} from 'node:path';

const LANGS = ['rust', 'csharp', 'ruby'];
const root = new URL('../docs/developer/', import.meta.url).pathname;
const bad = [];

function walk(dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p);
    else if (/\.mdx?$/.test(name)) check(p);
  }
}

function check(p) {
  const text = readFileSync(p, 'utf8');
  const fm = text.startsWith('---\n') ? text.slice(4, text.indexOf('\n---\n', 4)) : '';
  const list = fm.match(/^langs:\s*\[(.*)\]\s*$/m)?.[1] ?? '';
  const langs = list.split(',').map((s) => s.trim()).filter(Boolean);
  const classNames = fm.match(/^sidebar_class_name:\s*(.*)$/m)?.[1] ?? '';
  const classes = classNames.split(/\s+/).filter(Boolean);
  const classLangs = classes
    .filter((c) => c.startsWith('lang-') && c !== 'lang-item')
    .map((c) => c.slice(5));
  const where = p.slice(root.length);
  for (const l of langs) if (!LANGS.includes(l)) bad.push(`${where}: unknown language "${l}"`);
  if (langs.length === 0 && classes.length) bad.push(`${where}: sidebar_class_name without langs`);
  const same = langs.slice().sort().join() === classLangs.sort().join();
  if (langs.length && (!classes.includes('lang-item') || !same))
    bad.push(`${where}: langs [${langs}] and sidebar_class_name "${classes.join(' ')}" differ`);
}

walk(root);
if (bad.length) {
  console.error('check-langs:\n  ' + bad.join('\n  '));
  process.exit(1);
}
console.log('check-langs: ok');
