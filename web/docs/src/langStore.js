// The chosen language: `<html data-lang>` is the single source of truth (the inline script in
// docusaurus.config.js sets it before the first paint, the CSS in lang.css reads it). This is the
// React side: read it, change it, follow changes.
import {useSyncExternalStore} from 'react';
import {STORAGE_KEY, isLang} from './languages';

const read = () => {
  if (typeof document === 'undefined') return 'all';
  return document.documentElement.getAttribute('data-lang') || 'all';
};

function subscribe(onChange) {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, {attributes: true, attributeFilter: ['data-lang']});
  return () => observer.disconnect();
}

/** The chosen language id, or "all". */
export function useLang() {
  return useSyncExternalStore(subscribe, read, () => 'all');
}

/** Choose a language ("all" clears the choice). Remembered across pages and visits. */
export function setLang(id) {
  const next = isLang(id) ? id : 'all';
  document.documentElement.setAttribute('data-lang', next);
  try {
    if (next === 'all') localStorage.removeItem(STORAGE_KEY);
    else localStorage.setItem(STORAGE_KEY, next);
  } catch (e) {
    /* private mode: the choice lasts until the page closes */
  }
}
