# README banner source

`banner.html` renders `assets/readme/banner.png` (1280×317 at 2x).

The two fonts are not committed. Put them next to `banner.html` before rendering:

- `plus-jakarta-sans-latin-500-normal.woff2`: from the npm package `@fontsource/plus-jakarta-sans` (`files/` folder), e.g. `npm pack @fontsource/plus-jakarta-sans`.
- `JetBrainsMono-Medium.ttf`: from the JetBrains Mono release (`fonts/ttf/`), or `@fontsource/jetbrains-mono` (rename the 500 woff2 and update the `src` url).

Then render with Playwright: viewport 1280×317, `deviceScaleFactor: 2`, screenshot of `.b` with a transparent background.
