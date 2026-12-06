# Windows Microsoft Store screenshots

`design/store-art-windows/<locale>/*.png` for the nine locales (en-US, zh-Hans, ja, de-DE, fr-FR, es-ES, ko, pt-BR, it),
PNG, 1920x1080 or 2560x1440. `scripts/release/msstore.py` uploads every file in a locale's folder, sorted by name, and
refuses to run for real when a locale has none. A release dry run only warns.
