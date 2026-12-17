// @ts-check
import { defineConfig } from 'astro/config';
import mdx from '@astrojs/mdx';
import expressiveCode from 'astro-expressive-code';

export default defineConfig({
  output: 'static',
  trailingSlash: 'ignore',
  build: { format: 'directory' },
  prefetch: { prefetchAll: false, defaultStrategy: 'hover' },
  integrations: [
    expressiveCode({
      themes: ['github-dark-default', 'github-light-default'],
      themeCssSelector: (theme) => (theme.type === 'dark' ? '[data-theme="dark"]' : '[data-theme="light"]'),
      useDarkModeMediaQuery: false,
      styleOverrides: {
        borderRadius: '12px',
        borderColor: 'var(--hair)',
        codeFontFamily: 'var(--mono)',
        codeFontSize: '14px',
        codeLineHeight: '1.65',
        uiFontFamily: 'var(--sans)',
        codeBackground: 'var(--code-bg)',
        frames: {
          shadowColor: 'transparent',
          editorTabBarBackground: 'var(--code-bg)',
          terminalTitlebarBackground: 'var(--code-bg)',
          terminalBackground: 'var(--code-bg)',
          editorActiveTabIndicatorTopColor: 'transparent',
          frameBoxShadowCssValue: 'none',
        },
      },
    }),
    mdx(),
  ],
});
