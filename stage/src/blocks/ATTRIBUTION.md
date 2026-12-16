# Where the provider marks come from

The marks in `marks.ts` identify the providers of the assistant's brain on
the stage and in the window. Each was downloaded from the source below and
read on 2026-12-04; none was drawn or redrawn from a picture. The file is
generated data: the paths and colours are those of the sources.

These names and logos are trademarks of their respective owners. They are
used only to identify the owners' products; Clone Studio is not affiliated
with, endorsed or sponsored by any of them.

| Icon id | Product | Source of the file | Version or date | Licence stated for the file | Colours |
| --- | --- | --- | --- | --- | --- |
| `claude` | Claude, Claude Code (Anthropic) | Lobe Icons, `@lobehub/icons-static-svg`, `icons/claude.svg` (https://unpkg.com/@lobehub/icons-static-svg@1.107.0/icons/claude.svg) | 1.107.0 | MIT (the package; `stage/public/licenses/lobe-icons.txt`) | `#D97757`: the fill of https://claude.ai/favicon.svg (read 2026-12-04) and the hex Simple Icons 16.39.0 gives for Claude |
| `chatgpt` | ChatGPT, Codex (OpenAI) | Lobe Icons, `icons/openai.svg` (https://unpkg.com/@lobehub/icons-static-svg@1.107.0/icons/openai.svg) | 1.107.0 | MIT (the package) | one colour by nature (black or white in https://openai.com/favicon.svg, by colour scheme): drawn in the theme's text colour |
| `gemini` | Gemini (Google) | Lobe Icons, `icons/gemini-color.svg` (https://unpkg.com/@lobehub/icons-static-svg@1.107.0/icons/gemini-color.svg) | 1.107.0 | MIT (the package) | base `#3186FF`; linear gradients from `#08B962`, `#F94543` and `#FABC12` to transparent, as in the file |
| `antigravity` | Antigravity (Google) | The product's site, https://antigravity.google/favicon.svg | read 2026-12-04 | none stated | base `#3186FF`; blurred shapes `#FFE432`, `#FC413D`, `#00B95C`, `#FBBC04`, `#749BFF`, `#FFEE48` masked by the mark, as in the file |
| `opencode` | opencode | The project's repository, `packages/identity/mark.svg` and `mark-light.svg` (https://github.com/anomalyco/opencode/blob/1251a870cb384543c150c4a72fb101b55eec971b/packages/identity/mark.svg) | commit `1251a870cb384543c150c4a72fb101b55eec971b` | MIT (the repository; `stage/public/licenses/opencode.txt`) | one colour by nature (`#FFFFFF` and `#5A5858` on `#131010`; `#17181C` and `#E6E5E6` on `#FDFCFC`): the frame in the theme's text colour, the inner square the same at 0.3 (dark) or 0.1 (light) |
| `grok` | Grok (xAI) | Lobe Icons, `icons/grok.svg` (https://unpkg.com/@lobehub/icons-static-svg@1.107.0/icons/grok.svg) | 1.107.0 | MIT (the package) | one colour by nature: drawn in the theme's text colour |
| `copilot` | GitHub Copilot | Simple Icons, `icons/githubcopilot.svg` (https://github.com/simple-icons/simple-icons/blob/16.39.0/icons/githubcopilot.svg), which gives Primer's `copilot-24` (https://primer.style/foundations/icons/copilot-24) as its source | 16.39.0 | MIT (stated by Simple Icons for this icon; Primer Octicons' licence in `stage/public/licenses/primer-octicons.txt`) | `#000000` in Simple Icons, one colour by nature: drawn in the theme's text colour |

What differs from the files:

- Every file's own frame is dropped: the `<svg>` element, titles, and for
  the favicons the round or square background and the style that colours
  it. Only the mark's shapes are kept.
- `antigravity`: the mask is a luminance mask filled white instead of an
  alpha mask declared in a style attribute (the same picture); ids get a
  prefix unique to each drawing.
- `opencode`: the view box is the square around the mark.
- On the orb style of the presence, a mark is cut out of the disc in one
  colour (the page shows through): the disc's own colour would hide some of
  them.

Facts recorded while looking for the sources:

- Simple Icons 16.39.0 (CC0 for its data) has no icon for OpenAI, for xAI or
  Grok, nor for Antigravity (its `x` is another product's mark). It has
  Claude (`#D97757`), Google Gemini (one colour, `#8E75B2`: not used, the
  mark shown on https://gemini.google.com on 2026-12-04 is the four-colour
  one), GitHub Copilot and OpenCode.
- The Gemini mark on its own site is a PNG
  (`gemini_sparkle_4g_512_lt_…png` on `www.gstatic.com`); the vector used is
  Lobe Icons' drawing of the same mark, compared with that PNG by eye.
- The Claude, OpenAI and Grok shapes were already in the repository from
  Lobe Icons; they are identical to the files of 1.107.0.
- https://x.ai answered 403 to the download: no file of xAI's own was read.

Not verified: no owner's brand guidelines were read (the page
https://openai.com/brand/ was fetched only to look for a file, not read as
guidelines); whether each owner allows this use beyond naming its product is
not established here.
