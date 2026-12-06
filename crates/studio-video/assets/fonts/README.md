# Bundled title fonts

The fonts that designed titles can use on every platform, so a title looks the same everywhere and in
recordings. All are under the SIL Open Font License 1.1 (OFL); each family's licence text, with its
copyright line, is the `*-OFL.txt` file beside the fonts. The fonts are the **Latin** subsets
(letters, digits, punctuation and Western European accents) of the
[Fontsource](https://fontsource.org) packages (version 5.3.1, from the npm packages named below), kept
as WOFF; other scripts draw in Noto Sans (`crates/studio-slides/assets`, also OFL).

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
