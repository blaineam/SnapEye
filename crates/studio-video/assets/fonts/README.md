# Bundled title fonts

The fonts that designed titles can use on every platform, so a title looks the same everywhere and in
recordings. All are under the SIL Open Font License 1.1 (OFL); each family's licence text, with its
copyright line, is the `*-OFL.txt` file beside the fonts. Each family is a stack of subsets of the
[Fontsource](https://fontsource.org) packages (version 5.3.1, from the npm packages named below), kept
as WOFF: **Latin**, **Latin Extended** (Central and Eastern European, Turkish, Vietnamese-adjacent
accents) and, where the family has one, **Cyrillic**. A letter a family lacks is drawn letter by
letter from the next font that has it: the family's other subsets, then Noto Sans (Latin, Greek,
Cyrillic, Vietnamese; `crates/studio-slides/assets`, also OFL), then a font the platform has
(PingFang or Hiragino on macOS, Microsoft YaHei or Yu Gothic on Windows, Noto Sans CJK on Linux, for
Chinese, Japanese and Korean). Scripts that need shaping (Arabic, the Indic scripts, Thai) are not
shaped yet.

| Family | Style | Files | Package | Upstream project |
| --- | --- | --- | --- | --- |
| Inter | sans, UI | 400, 700 | @fontsource/inter | https://github.com/rsms/inter |
| Montserrat | sans, geometric | 400, 700 | @fontsource/montserrat | https://github.com/JulietaUla/Montserrat |
| Oswald | condensed headline | 400, 700 | @fontsource/oswald | https://github.com/googlefonts/OswaldFont |
| Bebas Neue | all-caps display | 400 | @fontsource/bebas-neue | https://github.com/dharmatype/Bebas-Neue |
| Playfair Display | serif display | 400, 700 | @fontsource/playfair-display | https://github.com/clauseggers/Playfair-Display |
| Lora | serif text | 400, 700 | @fontsource/lora | https://github.com/cyrealtype/Lora-Cyrillic |
| JetBrains Mono | monospace | 400, 700 | @fontsource/jetbrains-mono | https://github.com/JetBrains/JetBrainsMono |
| Pacifico | script | 400 | @fontsource/pacifico | https://github.com/googlefonts/Pacifico |

A test (`crates/studio-video/tests/fonts.rs`) fails if a listed family has no licence file or a file
that no family lists is here.
