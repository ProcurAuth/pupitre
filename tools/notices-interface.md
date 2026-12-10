## Files of the interface

These files are in `web/`. The binary embeds them. The page never loads them from another place. The file `tests/page/origins.json` lists each copied file, its origin and its edits. The tool `tests/page/check_page.py` checks the hash of each byte copy.

| Component | Version | Licence | Where |
| --- | --- | --- | --- |
| Styles of the front kit of Hune (through the first design) | Hune, commit `a55fff3` | MIT OR Apache-2.0 | `web/css/old.css`, `web/css/run19s.css`, `web/css/opts19s.css`, `web/css/details19s.css`. Each file is recorded in `tests/page/origins.json`. |
| Icon sprite of Pupitre, made from the sprite of Hune | Hune, commit `a55fff3` | MIT OR Apache-2.0 | `web/icons.svg`. The symbols come from the first design of Pupitre, with the ids `i-*` and `h-*`. The file names its origin in `tests/page/origins.json`. |
| Font Inter | 4.1 | SIL OFL-1.1 | `web/fonts/inter/`, with its `LICENSE` |
| Icons: the paths of `chevron-down`, `chevron-right`, `chevron-up` and the spinner | see the file | MIT (Tabler Icons) | `web/icons.svg` |
| Argon2id of `@noble/hashes` | 2.5.0 | MIT | `web/js/vendor/argon2id.js`, built by `tools/vendor-argon2/build.sh` |

### Tabler Icons licence

Four icons of the sprite have the same paths as Tabler Icons (`chevron-down`, `chevron-right`, `chevron-up` and `loader-2`). The licence text of Tabler Icons is:

```text
MIT License

Copyright (c) 2020-2025 Paweł Kuna

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Inter

The font file is `InterVariable.woff2`. It is a Font Software under the SIL Open Font License, Version 1.1. Pupitre does not sell the font by itself and does not change it. The licence text is the file `web/fonts/inter/LICENSE`:

```text
@@OFL@@
```

### Noble hashes licence

The file `web/js/vendor/argon2id.js` holds the Argon2id code of `@noble/hashes` 2.5.0, bundled and tree-shaken. The record `web/js/vendor/argon2id.provenance.json` names the source and the build. The licence text of `@noble/hashes` is:

```text
MIT License

Copyright (c) 2022 Paul Miller (https://paulmillr.com)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

