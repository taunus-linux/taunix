import React from 'react';
import Link from '@docusaurus/Link';
import {isLang, labelOf} from '../languages';
import {setLang, useLang} from '../langStore';

/**
 * On a page that is not for the chosen language (opened from a link or a search): say so and offer
 * the way out. `langs` is the page's front matter `langs`; no `langs` means every language.
 */
export default function LangNotice({langs}) {
  const lang = useLang();
  const list = (langs || []).filter(isLang);
  if (!list.length || lang === 'all' || list.includes(lang)) return null;
  const names = list.map(labelOf).join(' / ');
  return (
    <div className="alert alert--warning margin-bottom--md" role="note">
      This page is about <strong>{names}</strong>; you picked <strong>{labelOf(lang)}</strong>.{' '}
      {list.map((id) => (
        <button
          key={id}
          type="button"
          className="button button--sm button--secondary margin-right--sm"
          onClick={() => setLang(id)}>
          Show {labelOf(id)}
        </button>
      ))}
      <Link to={`/developer/sdk/`}>Go to the {labelOf(lang)} guide</Link>
    </div>
  );
}
