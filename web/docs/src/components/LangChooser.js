import React from 'react';
import clsx from 'clsx';
import {LANGUAGES} from '../languages';
import {setLang, useLang} from '../langStore';
import styles from './LangChooser.module.css';

/** Big buttons for the start page: what are you writing in? */
export default function LangChooser() {
  const lang = useLang();
  return (
    <div className={styles.row}>
      {LANGUAGES.map((l) => (
        <button
          key={l.id}
          type="button"
          className={clsx(styles.card, lang === l.id && styles.chosen)}
          aria-pressed={lang === l.id}
          onClick={() => setLang(l.id)}>
          <strong>{l.label}</strong>
          <span>{l.blurb}</span>
        </button>
      ))}
    </div>
  );
}
