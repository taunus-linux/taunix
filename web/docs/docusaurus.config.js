// @ts-check
// The Taunus Linux documentation (docs.taunus-linux.org). Content: docs/ (Markdown).
import {themes as prismThemes} from 'prism-react-renderer';
import {LANGUAGES, STORAGE_KEY} from './src/languages';

const repo = 'https://github.com/taunus-linux/taunix';

const langScript = `(function () {
  var d = document.documentElement, k = '${STORAGE_KEY}', l;
  var ids = ${JSON.stringify(LANGUAGES.map((x) => x.id))};
  var known = function (id) { return ids.indexOf(id) >= 0; };
  try {
    l = new URLSearchParams(location.search).get('lang');
    if (known(l)) localStorage.setItem(k, l); else l = localStorage.getItem(k);
  } catch (e) {}
  d.setAttribute('data-lang', known(l) ? l : 'all');
})()`;

/** @type {import('@docusaurus/types').Config} */
const config = {
  title: 'Taunus Linux',
  tagline: 'One Linux for touch screens and TVs, every pixel in Rust',
  favicon: 'img/favicon.png',
  future: {v4: true},
  url: 'https://docs.taunus-linux.org',
  baseUrl: '/',
  onBrokenLinks: 'throw',
  // .md is plain CommonMark (no JSX), .mdx is MDX
  markdown: {format: 'detect', hooks: {onBrokenMarkdownLinks: 'throw'}},
  i18n: {defaultLocale: 'en', locales: ['en']},
  // The chosen programming language goes on <html data-lang> before the first paint (no flash of
  // the wrong language). ?lang=ruby in a link chooses it too. Read by src/css/lang.css and
  // src/langStore.js; the ids are src/languages.js.
  headTags: [{tagName: 'script', attributes: {}, innerHTML: langScript}],
  presets: [
    [
      'classic',
      /** @type {import('@docusaurus/preset-classic').Options} */
      ({
        docs: {
          routeBasePath: '/',
          sidebarPath: './sidebars.js',
          editUrl: `${repo}/tree/main/web/docs/`,
        },
        blog: false,
        theme: {customCss: ['./src/css/custom.css', './src/css/lang.css']},
      }),
    ],
  ],
  themeConfig:
    /** @type {import('@docusaurus/preset-classic').ThemeConfig} */
    ({
      colorMode: {respectPrefersColorScheme: true},
      navbar: {
        title: 'Taunus Linux',
        logo: {alt: 'Taunus Linux', src: 'img/logo.png'},
        items: [
          {type: 'docSidebar', sidebarId: 'devices', position: 'left', label: 'Devices'},
          {type: 'docSidebar', sidebarId: 'user', position: 'left', label: 'User guide'},
          {type: 'docSidebar', sidebarId: 'developer', position: 'left', label: 'Developers'},
          {type: 'custom-langPicker', position: 'right'},
          {href: 'https://taunus-linux.org', label: 'Website', position: 'right'},
          {href: repo, label: 'GitHub', position: 'right'},
        ],
      },
      footer: {
        style: 'dark',
        links: [
          {
            title: 'Docs',
            items: [
              {label: 'Devices', to: '/devices'},
              {label: 'User guide', to: '/user'},
              {label: 'Developers', to: '/developer'},
            ],
          },
          {
            title: 'Project',
            items: [
              {label: 'Website', href: 'https://taunus-linux.org'},
              {label: 'GitHub', href: repo},
            ],
          },
          {
            title: 'Built with',
            items: [
              {label: 'Slint', href: 'https://slint.dev'},
              {label: 'Alpine Linux', href: 'https://alpinelinux.org'},
            ],
          },
        ],
        copyright:
          `Copyright © ${new Date().getFullYear()} the Taunus Linux authors. GPL-3.0-or-later.`,
      },
      prism: {
        theme: prismThemes.github,
        darkTheme: prismThemes.dracula,
        additionalLanguages: ['rust', 'toml', 'bash', 'json'],
      },
    }),
};

export default config;
