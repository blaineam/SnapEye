# Store notes

English texts: `apple-whats-new.txt`, `play-whats-new.txt`, `msstore-whats-new.txt`.

Localized listings for the nine languages (en-US and the owner's Big 8: zh-Hans, ja, de-DE, fr-FR, es-ES, ko, pt-BR, it):

- `play/<locale>/{title,short,full,whats-new}.txt`: Google Play (limits 30, 80, 4000, 500).
- `msstore/<locale>/{description,short,features,keywords,release-notes}.txt`: Microsoft Store (features and keywords one per line).
- `apple-review-notes.txt`: the Notes field of App Review Information (English, 4000 characters at most); `asc.py review` sends it with each submission. `apple-review/` holds the Resolution Center reply, the review recording shot list and what each answer rests on (not sent).
- Apple copy lives in the owner's `appstore-metadata.<locale>.md` files (rocket and Levi format, not in git).
- Flathub: `packaging/linux/io.github.blaineam.SnapEye.metainfo.xml` carries `xml:lang` summary and description.

The translations were written by Claude, not by native speakers: have a native speaker skim the marketing text before the
first submission. `scripts/release/tests/test_store_notes_i18n.py` checks limits and wording rules.
