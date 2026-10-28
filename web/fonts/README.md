# Browser Chinese font fallback

`MythSurvivorsSansSC-Regular.ttf` is a renamed, static-weight Unicode subset of
**Noto Sans SC**, distributed under the **SIL Open Font License 1.1**. The full
copyright notice and license are in [OFL.txt](OFL.txt). This is an independent
font asset, not a font copied from Windows or the installed game.

The upstream source is pinned to Google Fonts commit
`a85815a42757630ce188fdad368c2dfc444d4773`. See [provenance.json](provenance.json)
for the exact download URL, source Git blob/SHA-256, derivative SHA-256 and
Unicode ranges. The derivative retains the original copyright/OFL name records
and uses the new family **Myth Survivors Sans SC**.

The 400-weight, unhinted TTF retains the upstream basic CJK ideographs in
U+4E00–U+9FFF, Chinese punctuation, Latin text and common UI symbols. Its
upstream version lacks the 16 newer characters U+9FF0–U+9FFF; it does not claim
support for all Unicode extensions. This fixed range is independent
of the current menu copy, so new Chinese classes and map names do not require
regenerating a text-specific subset.

The Web bootstrap downloads and verifies this file only when the asset index
contains no ARKai/ARHei CJK font. The bytes feed both egui and the FrameXML
fontdue renderer; original WoW fonts remain in use for glyphs they support.
`Build-Web.ps1` copies this whole directory, including the license/provenance,
into the distributable `web/dist/fonts/`. The font is not embedded in the WASM
or added to the asset MPQ.

To reproduce, install `fonttools==4.60.1` in a local Python environment and run
`python scripts/Build-WebFont.py`. The script verifies pinned official source
Git blobs and caches the full source in ignored `artifacts/font-source/`.
After regeneration, update `fallbackCjkFont` in `web/boot.js` if the output
size/hash changed. The generated font and derivative remain under OFL 1.1.
