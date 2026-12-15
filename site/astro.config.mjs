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
          href: 'https://github.com/greysquirr3l/gpui_ohmy',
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
      sidebar: [
        {
          label: 'Getting started',
          items: [{ autogenerate: { directory: 'getting-started' } }],
        },
        {
          label: 'Guides',
          items: [{ autogenerate: { directory: 'guides' } }],
        },
        {
          label: 'For AI agents',
          items: [{ autogenerate: { directory: 'for-agents' } }],
        },
      ],
    }),
  ],
});
