// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

// Sparklemotion. Industrial, monochrome, charcoal.
// The library is a systems library: the documentation reads like a specification.
export default defineConfig({
  site: 'https://greysquirr3l.github.io',
  base: '/sparklemotion',
  integrations: [
    starlight({
      title: 'Sparklemotion',
      description:
        'Desktop UI from HTML and CSS, laid out by a Rust engine and painted by GPUI.',
      logo: {
        dark: './public/logo-dark.svg',
        light: './public/logo-light.svg',
        alt: 'Sparklemotion',
      },
      favicon: '/favicon.svg',
      customCss: [
        './src/styles/fonts.css',
        './src/styles/brand.css',
        './src/styles/custom.css',
      ],
      social: [
        {
          icon: 'github',
          label: 'GitHub',
          href: 'https://github.com/greysquirr3l/sparklemotion',
        },
      ],
      // Follow the system's colour scheme on a first visit, and remember the
      // reader's choice after that. The toggle works either way.
      head: [
        {
          tag: 'script',
          content:
            "(function(){try{var t=localStorage.getItem('starlight-theme');if(t==='light'||t==='dark'){document.documentElement.dataset.theme=t;return}var s=window.matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light';document.documentElement.dataset.theme=s;localStorage.setItem('starlight-theme',s)}catch(e){}})();",
        },
      ],
      // The order of the sidebar is the order a reader should take, not the order
      // the files happen to sit in. Each entry names a page; the label is the page's
      // own title. A new page is one line here.
      sidebar: [
        {
          label: 'Getting started',
          items: [
            { slug: 'getting-started/installation' },
            { slug: 'getting-started/quickstart' },
            { slug: 'getting-started/modes' },
            { slug: 'getting-started/examples' },
          ],
        },
        {
          label: 'Guides',
          items: [
            { slug: 'guides' },
            { slug: 'guides/wiring' },
            { slug: 'guides/html-macro' },
            { slug: 'guides/css-support' },
            { slug: 'guides/css-shim' },
            { slug: 'guides/scroll-snap' },
          ],
        },
        {
          label: 'For AI agents',
          items: [
            { slug: 'for-agents/working-agreement' },
            { slug: 'for-agents/preflight' },
            { slug: 'for-agents/known-gaps' },
          ],
        },
      ],
    }),
  ],
});
