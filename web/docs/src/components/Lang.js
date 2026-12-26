import React from 'react';
import {labelOf} from '../languages';

/**
 * Content for one or more languages; the others never see it.
 *   <Lang for="ruby"> … </Lang>             a block
 *   <Lang for={['csharp', 'ruby']} inline>  words inside a sentence
 * Nothing chosen yet: every block shows, with its language named, so no page is empty.
 */
export default function Lang({for: langs, inline = false, children}) {
  const list = Array.isArray(langs) ? langs : [langs];
  const Tag = inline ? 'span' : 'div';
  return (
    <Tag
      className={inline ? 'lang-inline' : 'lang-block'}
      data-langs={list.join(' ')}
      data-label={list.map(labelOf).join(' / ')}>
      {children}
    </Tag>
  );
}
