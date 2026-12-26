// The design guideline's single source is docs/DESIGN.md in the repository; copy it into the site
// before a build.
import {readFileSync, writeFileSync} from 'node:fs';

const src = new URL('../../../docs/DESIGN.md', import.meta.url);
const dst = new URL('../docs/developer/design/guidelines.md', import.meta.url);
// one h1 per page
const body = readFileSync(src, 'utf8').replace(/^# .*\n/, '').replace(/^# /gm, '## ');
const head = `---
title: Design guidelines
sidebar_position: 1
custom_edit_url: https://github.com/taunus-linux/taunix/edit/main/docs/DESIGN.md
---

<!-- Generated from docs/DESIGN.md by scripts/sync-design.mjs; edit that file. -->

# Design guidelines
`;
writeFileSync(dst, head + body);
