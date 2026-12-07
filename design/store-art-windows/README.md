# Microsoft Store screenshots (1920x1080)

Eight images per listing language (en-US, zh-Hans, ja, de-DE, fr-FR, es-ES, ko, pt-BR, it): the area picker with its
size readout, markup, the capture toolbar, Settings, and Studio (two-camera program, four-camera layout, audio mixer,
rundown).

The pictures inside are **real captures of the app**: the "Store screens (Windows)" workflow
(`.github/workflows/store-screens-windows.yml`) runs the real Windows app on a 1920x1080 runner
(`scripts/ci/windows-store-shots.ps1`), with a demo picture as the desktop and demo content in Markup and Studio, and
frames each capture with a headline (`scripts/store-art/windows.py`, Windows fonts). The app's own text in the captures
is English; only the headlines are translated. Studio shows the real engine with coloured demo cameras, because the
runner has no camera. To regenerate: run the workflow, download the `store-art-windows` artifact and copy it here.
Previews for the gallery (`design/screens/store-art/index.html`) are in `design/screens/store-art/windows-store/`.

The Studio pictures show the sample studio (design/demo-studio; its camera photographs have their own terms, see
SOURCES.md there) with its marks visible, as a new install shows it; `SNAPEYE_HIDE_SAMPLE_MARKS=1` captures without
them. All eight shots are taken in each listing language (sample scene, channel and cue names stay English), with
Windows set to the dark theme (the app follows the system theme).
