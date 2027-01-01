# Third-party notices

Zeron bundles the following syntax-highlighting components. Unless noted otherwise, their parsers and queries are consumed from the pinned Rust crates listed in `Cargo.lock`. The Kotlin highlight query is maintained as Zeron source code and is not attributed to the grammar crate.

| Component | Version | License | Source |
| --- | --- | --- | --- |
| Tree-sitter | 0.26.11 | MIT | https://github.com/tree-sitter/tree-sitter |
| Tree-sitter highlight | 0.26.11 | MIT | https://github.com/tree-sitter/tree-sitter |
| Tree-sitter Rust grammar and queries | 0.24.2 | MIT | https://github.com/tree-sitter/tree-sitter-rust |
| Tree-sitter JavaScript grammar and queries | 0.25.0 | MIT | https://github.com/tree-sitter/tree-sitter-javascript |
| Tree-sitter TypeScript grammar and queries | 0.23.2 | MIT | https://github.com/tree-sitter/tree-sitter-typescript |
| Tree-sitter Python, Go, JSON, Bash, HTML, CSS, C, C++, C#, Java, Ruby and PHP grammars and queries | pinned in `Cargo.lock` | MIT | https://github.com/tree-sitter |
| Tree-sitter TOML, Markdown, YAML, Swift, SQL, Lua, Nix, Make and Containerfile grammars and queries | pinned in `Cargo.lock` | MIT-compatible; see each crate | Crate repositories recorded in `Cargo.lock` |
| Tree-sitter Kotlin grammar | 1.1.0 | MIT | https://github.com/tree-sitter-grammars/tree-sitter-kotlin |

Zeron also uses the following editor foundations from the pinned `zeronsh/gpui-component` fork. The fork aligns these crates with the same GPUI revision used by Comet.

| Component | Version | License | Source |
| --- | --- | --- | --- |
| gpui-base | 0.5.2 (`ed27327`) | Apache-2.0 | https://github.com/zeronsh/gpui-component |
| Ropey | 2.0.0-beta.1 | MIT | https://github.com/cessen/ropey |

Zeron's own source code is licensed under the terms in `LICENSE`. Bundled third-party components retain their respective licenses and notices.

## Symbols

Zeron bundles the SVG icon set and filename/folder associations from
[Symbols](https://github.com/miguelsolorio/vscode-symbols/tree/296ef1b62287fb2315cb5651e552e09e8c8e1de8).
Symbols is MIT licensed. The complete upstream license and copyright notice is
retained at `crates/ui/assets/file-icons/LICENSE.symbols`.

## Math fonts

zatex (`crates/zatex`) bundles unmodified math fonts for rendering LaTeX
(`bundled` feature). Each font's license and copyright notice is retained
beside it in `crates/zatex/fonts/`: the SIL Open Font License 1.1 (`OFL-*.txt`)
or the GUST Font License (`GUST-FONT-LICENSE.txt`, LPPL 1.3c).

| Font | Version | License | Source |
| --- | --- | --- | --- |
| Fira Math | 0.3.4 | OFL-1.1 | https://github.com/firamath/firamath |
| STIX Two Math | 2.13 | OFL-1.1 | https://github.com/stipub/stixfonts |
| New Computer Modern Math (Book) | 8.1.1 | GUST Font License | https://ctan.org/pkg/newcomputermodern |
| Libertinus Math | 7.051 | OFL-1.1 | https://github.com/alerque/libertinus |
| TeX Gyre Pagella Math | 1.632 | GUST Font License | https://ctan.org/pkg/tex-gyre-math |
| Euler Math | 0.75 | OFL-1.1 | https://ctan.org/pkg/euler-math |

## Bundled theme palette adaptations

Zeron includes manually curated palette adaptations derived from the projects
below. The source repository and exact audited revision are also embedded in
each resolved theme variant. These projects are not affiliated with or endorsed
by Zeron. Their names identify the corresponding palette adaptations.

| Theme project | Audited revision | License and upstream notice |
| --- | --- | --- |
| Visual Studio Code Dark+/Light+ | `e33d147d4c0fa65ce17cb73ec9d798f064b4bf1f` | [MIT](https://github.com/microsoft/vscode/blob/e33d147d4c0fa65ce17cb73ec9d798f064b4bf1f/LICENSE.txt) |
| Catppuccin for VS Code | `befc9e6fc41980f4241408f7049755d47c06ff45` | [MIT](https://github.com/catppuccin/vscode/blob/befc9e6fc41980f4241408f7049755d47c06ff45/LICENSE) |
| Tokyo Night VS Code Theme | `7c0f11eaef322f293621ca7befe462214b7ea468` | [MIT](https://github.com/tokyo-night/tokyo-night-vscode-theme/blob/7c0f11eaef322f293621ca7befe462214b7ea468/LICENSE.txt) |
| Dracula for Visual Studio Code | `1b9ecf4d7e0c8cc2e2e890a7a41ad1db5fff1e6c` | [MIT](https://github.com/dracula/visual-studio-code/blob/1b9ecf4d7e0c8cc2e2e890a7a41ad1db5fff1e6c/LICENSE) |
| GitHub VS Code Theme | `cd78e5e4e7bcf132a6f428ae0f32264bb1b729cf` | [MIT](https://github.com/primer/github-vscode-theme/blob/cd78e5e4e7bcf132a6f428ae0f32264bb1b729cf/LICENSE) |
| Ayu for VS Code | `444ef92911cb75c3933c8003e3a7c79b6b6c914f` | [MIT](https://github.com/ayu-theme/vscode-ayu/blob/444ef92911cb75c3933c8003e3a7c79b6b6c914f/LICENSE) |
| Gruvbox Theme | `ca3b8ad203e84a884ca33fb84b5795cf43032709` | [MIT](https://github.com/jdinhify/vscode-theme-gruvbox/blob/ca3b8ad203e84a884ca33fb84b5795cf43032709/LICENSE) |
| Rosé Pine for VS Code | `d8f5ebe8e096fa833e997c07eb7685ee1677a4ba` | [MIT](https://github.com/rose-pine/vscode/blob/d8f5ebe8e096fa833e997c07eb7685ee1677a4ba/LICENSE) |
| Nord Visual Studio Code | `8ead09822c02d0d49d0f764104505e5a34d3689f` | [MIT](https://github.com/nordtheme/visual-studio-code/blob/8ead09822c02d0d49d0f764104505e5a34d3689f/license) |
| One Dark Pro | `e6ccf638d5b69aa38cd1005edb0ee7ba7ef6fedc` | [MIT](https://github.com/Binaryify/OneDark-Pro/blob/e6ccf638d5b69aa38cd1005edb0ee7ba7ef6fedc/LICENSE.txt) |
| Atom One Dark Theme | `a8be970644982221f9b61fb1c4b3da74b4beab79` | [MIT](https://github.com/akamud/vscode-theme-onedark/blob/a8be970644982221f9b61fb1c4b3da74b4beab79/LICENSE) |
| Night Owl | `cc291eba7976b20d7c66bde6883c27b902196b07` | [MIT](https://github.com/sdras/night-owl-vscode-theme/blob/cc291eba7976b20d7c66bde6883c27b902196b07/LICENSE.md) |
| Winter is Coming | `260547834cb6ac37dd5b8bb5842cc1c8d3164946` | [MIT](https://github.com/johnpapa/vscode-winteriscoming/blob/260547834cb6ac37dd5b8bb5842cc1c8d3164946/LICENSE.md) |
| Palenight Theme | `6291efaace90855abe3d79025327ca41b9a3138c` | [MIT](https://github.com/whizkydee/vscode-palenight-theme/blob/6291efaace90855abe3d79025327ca41b9a3138c/license.md) |
| SynthWave '84 | `ecfa2fe1279f7233663fa3f98a96e6756000567b` | [MIT](https://github.com/robb0wen/synthwave-vscode/blob/ecfa2fe1279f7233663fa3f98a96e6756000567b/LICENSE) |
| Shades of Purple | `e8eb49f33e5db05ceba6677367b33ddb27ad821c` | [MIT text with an additional “With condition” section](https://github.com/ahmadawais/shades-of-purple-vscode/blob/e8eb49f33e5db05ceba6677367b33ddb27ad821c/LICENSE.md); Zeron is MIT-licensed, satisfying the stated condition |
| Cobalt2 | `c4e9574372b85afad1682ed0fdd1ac0411c62512` | [MIT](https://github.com/wesbos/cobalt2-vscode/blob/c4e9574372b85afad1682ed0fdd1ac0411c62512/LICENSE) |
| Andromeda | `d1abb48c69493000aa0133a32d594eb25e523d4f` | [MIT](https://github.com/EliverLara/Andromeda/blob/d1abb48c69493000aa0133a32d594eb25e523d4f/LICENSE.md) |

The palette values are adapted under the corresponding upstream license. The
linked license pages contain each project's copyright and permission notice and
are pinned to the same revision as the adapted source.

Copyright notices retained from those pinned upstream licenses:

- Copyright (c) 2015 - present Microsoft Corporation
- Copyright (c) 2021 Catppuccin
- Copyright (c) 2018-present Enkia
- Copyright (c) 2016 Dracula Theme
- Copyright (c) 2020 Primer
- Copyright (c) 2016 Ike Kurghinyan
- Copyright © 2017 JD
- Copyright (c) 2021 Rosé Pine
- Copyright (c) 2016-present Sven Greb <development@svengreb.de> (https://www.svengreb.de)
- Copyright (c) 2013-2022 Binaryify
- Copyright (c) 2015 Mahmoud Ali
- Copyright (c) 2018 Sarah Drasner
- Copyright (c) 2015-2017 JohnPapa.net, LLC
- Copyright (c) 2017-present Olaolu Olawuyi
- Copyright (c) 2019 Robb Owen
- Copyright (c) 2015-∞ Ahmad Awais
- Copyright (c) 2018 Wes Bos, Roberto Achar
- Copyright (c) 2017 <eliverlara@gmail.com>

The common MIT permission notice for the adaptations above follows:

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the “Software”), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in
> all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

The pinned Shades of Purple license additionally says that anything built with
it should also be MIT licensed. Zeron is distributed under MIT terms.

## transcribe.cpp

transcribe.cpp 0.6.0, built into Zeron through `transcribe-cpp-sys` for dictation.

MIT License

Copyright (c) 2026 The transcribe.cpp authors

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

## ggml

ggml, vendored by transcribe.cpp 0.6.0.

MIT License

Copyright (c) 2023-2026 The ggml authors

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

## LobeHub icons

NVIDIA's and Cohere's marks in Settings → Voice, from `@lobehub/icons-static-svg` 1.102.0.

MIT License

Copyright (c) 2023 LobeHub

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

## Native browser host

The macOS browser uses [Wry 0.56.0](https://github.com/tauri-apps/wry/tree/wry-v0.56.0)
(MIT OR Apache-2.0) to host the system WebKit engine, with the `objc2` family
of bindings (MIT) and `block2` (MIT). Exact versions and transitive dependencies
are pinned in `Cargo.lock`. The browser integration is independently written
Zeron code.

The Zui native overlay renderer adapts Apache-2.0 GPUI code from
[`egoist/zed` at `57bd4fe`](https://github.com/egoist/zed/tree/57bd4fe181639797d395978d5de17bc9e10a6219/crates/gpui_macos).
Attribution is retained in the pinned Zui dependency’s `NOTICE`.

## Optional desktop dictation

Parakeet Ultra model weights are by Moondream (post-trained from NVIDIA Parakeet TDT 0.6B v3) under CC BY 4.0. The optional download is handy-computer's Q8_0 GGUF conversion, pinned to revision `a1539be1b849ea7463b88343e5277b373d0c4ea9`, with SHA-256 verification. Original: https://huggingface.co/moondream/parakeet-ultra. Conversion: https://huggingface.co/handy-computer/parakeet-ultra-gguf. License: https://creativecommons.org/licenses/by/4.0/.

Cohere Transcribe 2.0 and Cohere Transcribe 2.0 Nano model weights are by Cohere under the Apache License 2.0. The optional downloads are handy-computer's Q6_K GGUF conversions, pinned to revisions `c5ee570b152bafdede71a08da15a10526d889209` and `e964315c3683c5c767418452ccce0819f455ac11`, with SHA-256 verification. Originals: https://huggingface.co/CohereLabs/cohere-transcribe-2.0 and https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano. Conversions: https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf and https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf. License: https://www.apache.org/licenses/LICENSE-2.0. They come with a language-ID model: SpeechBrain's ECAPA-TDNN on VoxLingua107 (Apache License 2.0, https://huggingface.co/speechbrain/lang-id-voxlingua107-ecapa), in handy-computer's Q8_0 GGUF conversion pinned to revision `e59f0f3847e77723b7d58447ef9456fa0c7e9436` (https://huggingface.co/handy-computer/lang-id-voxlingua107-ecapa-gguf), with SHA-256 verification.

Settings → Voice names each model's makers with their marks (referential use; the marks are their owners' trademarks): NVIDIA's and Cohere's from LobeHub's icon set (`@lobehub/icons-static-svg` 1.102.0, MIT, © LobeHub, https://github.com/lobehub/lobe-icons), and Moondream's traced to vector from its official image (https://moondream.ai/images/moondream_logo_color.png). In `apps/zgx/ui/assets/icons`.

Native runtime dependencies: transcribe.cpp 0.6.0 via transcribe-cpp/transcribe-cpp-sys (MIT), with the ggml, miniz and Silero VAD code it vendors (MIT), cpal 0.17.3 (Apache-2.0), and rubato 0.16.2 (MIT). See `crates/voice/NOTICE.md` for conversion provenance, changes, runtime and supported languages. Models are not included in the application bundle.

## Zeron in zgx (`apps/zgx`)

The zgx interface bundles the following. Zeron's own source code there is
licensed under `LICENSE`, like the rest of the repository.

**Fonts.** Each font's licence is retained beside it in `apps/zgx/fonts/`.

| Font | License | Source | Licence file |
| --- | --- | --- | --- |
| Geist and Geist Mono | OFL-1.1 | https://github.com/vercel/geist-font | `Geist-OFL.txt` |
| Instrument Serif | OFL-1.1 | https://github.com/Instrument/instrument-serif | `InstrumentSerif-OFL.txt` |

**Mermaid diagrams.** `apps/zgx/src/mermaid.rs` draws Mermaid with
[Merman 0.11.0](https://github.com/Latias94/merman) (Copyright (c) 2026
merman contributors). Exact versions are pinned in `apps/zgx/Cargo.lock`.
Merman's crates carry these licences. Each crate's licence, notices and the
licences of what it adapts ship with the app in `licenses/merman/<crate>/`
(from `apps/zgx/licenses/merman/`).

| Crate | License | Notes |
| --- | --- | --- |
| `merman`, `merman-core`, `merman-model`, `merman-markup`, `merman-render`, `merman-theme-contract`, `merman-layout-elk` | MIT OR Apache-2.0 | |
| `merman-unicode-linebreak` | Apache-2.0 | A modified copy of [unicode-linebreak 0.1.5](https://github.com/axelf4/unicode-linebreak); its licence and notices ship in `licenses/merman/merman-unicode-linebreak/` |
| `roughr-merman` | MIT | A fork of roughr, Copyright (c) 2022 Orhan Balci and (c) 2019 Preet Shihn |
| `merman-elk-layered` | **EPL-2.0** | A translation of [Eclipse ELK](https://github.com/eclipse-elk/elk)'s layered layout, used to lay out flowcharts. Its source, unmodified, is available from [crates.io](https://crates.io/crates/merman-elk-layered/0.11.0) and [the Merman repository](https://github.com/Latias94/merman/tree/main/crates/merman-elk-layered); the EPL-2.0 text is at https://www.eclipse.org/legal/epl-2.0/ and ships as `licenses/merman/merman-elk-layered/LICENSES/EPL-2.0.txt`. Zeron's own code is not licensed under the EPL. |

**Solar icons.** Most interface glyphs, in `apps/zgx/ui/assets/icons/ui/`
(also carried as code in `apps/zgx/ui/ds/icon_svgs.luau`) and in
`crates/ui/src/icons.rs`, are from the Solar Icons set (Linear weight) by
480 Design, https://github.com/480-Design/Solar-Icon-Set, licensed under the
Creative Commons Attribution 4.0 International License
(https://creativecommons.org/licenses/by/4.0/). Some are adapted (resized,
mirrored or recoloured), and a few are drawn by Zeron in the same style.
"Solar Icons by 480 Design."

**File icons.** `apps/zgx/ui/assets/icons/files/` is a copy of the Symbols set
listed above (MIT), with lightened variants for dark appearances; its licence
is retained there as `LICENSE.symbols`.

**Emoji data.** `apps/zgx/ui/ds/emoji_data.luau` is generated by
`apps/zgx/tools/emoji_data.py` from Unicode's `emoji-test.txt` (Emoji 15.1,
https://unicode.org/Public/emoji/) and CLDR's English and Chinese annotations
(https://github.com/unicode-org/cldr-json). Both are covered by the Unicode
License v3:

> UNICODE LICENSE V3
>
> COPYRIGHT AND PERMISSION NOTICE
>
> Copyright © 1991-2023 Unicode, Inc.
>
> NOTICE TO USER: Carefully read the following legal agreement. BY
> DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
> SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
> TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
> DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.
>
> Permission is hereby granted, free of charge, to any person obtaining a
> copy of data files and any associated documentation (the "Data Files") or
> software and any associated documentation (the "Software") to deal in the
> Data Files or Software without restriction, including without limitation
> the rights to use, copy, modify, merge, publish, distribute, and/or sell
> copies of the Data Files or Software, and to permit persons to whom the
> Data Files or Software are furnished to do so, provided that either (a)
> this copyright and permission notice appear with all copies of the Data
> Files or Software, or (b) this copyright and permission notice appear in
> associated Documentation.
>
> THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
> KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
> MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
> THIRD PARTY RIGHTS.
>
> IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
> BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
> OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
> WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
> ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
> FILES OR SOFTWARE.
>
> Except as contained in this notice, the name of a copyright holder shall
> not be used in advertising or otherwise to promote the sale, use or other
> dealings in these Data Files or Software without prior written
> authorization of the copyright holder.

**Git logo.** The Git plugin's icon (`apps/zgx/plugins-builtin/git/icon.svg`)
is the Git logo by Jason Long, licensed under the Creative Commons Attribution
3.0 Unported License (https://creativecommons.org/licenses/by/3.0/); see
https://git-scm.com/downloads/logos.

**Theme templates.** zgx's built-in theme templates
(`apps/zgx/src/plugins/theme_templates.rs`) are the palette adaptations listed
under "Bundled theme palette adaptations" above, written out as templates for
the families that have both a light and a dark variant: Visual Studio Code
Dark+/Light+, Catppuccin, Tokyo Night, GitHub, Ayu, Gruvbox, Rosé Pine, Night
Owl and Winter is Coming. Each is MIT licensed; the copyright notices and the
MIT permission notice above apply to them, and each template's `theme.luau`
names its upstream project, revision and licence.

**Agent and service logos.** The agent, model-provider, registry and service
marks in `apps/zgx/ui/assets/icons/` (including `registry/`) and any logos
fetched from the ACP registry are trademarks of their respective owners. They
are used only to identify the corresponding products, and their use does not
imply affiliation with or endorsement by those owners.

**Original artwork.** The intro's cloud layers and plates
(`apps/zgx/ui/assets/art/clouds-*.png`, `plate-*.jpg`) and
`apps/zgx/ui/assets/favicons/ios.png` are original Zeron artwork, not
third-party material.
