# gyuttopdf

PDF files, smaller. One Rust binary, no runtime to install.

[日本語](README.ja.md)

I read a Zenn article about beating Ghostscript with a hand-written Rust
implementation and wanted to see how far the same ideas would go as a CLI.
The article is "[Beating Ghostscript, the 40-year industry standard, with a
hand-written Rust implementation](https://zenn.dev/ikora/articles/b50ca6275eddc9)".
Its app, Karui, is closed source. I took the techniques and wrote the code
myself. Every dependency is permissively licensed.

One difference matters. Ghostscript interprets each page and rebuilds the
document. gyuttopdf keeps the original objects and shrinks them in place, so
the structure tree, annotations, and forms survive. The price is that some
conversions cannot be done equivalently. Those get skipped, with a note
explaining why, instead of silently changing the document. And since I had no
rule against using Ghostscript, `--via-gs` hands the file to an installed copy
when redistillation is the right tool. `--chain gs,strong` runs both.

## Does it work?

Measured on 2026-12-27 against five PDFs I had at hand, the arXiv Attention
paper, and a synthetic sample. Bytes.

| PDF | Original | standard | strong | redistill | gs /ebook |
|---|---:|---:|---:|---:|---:|
| Business document A (9 pages) | 444,678 | 270,918 | 183,043 | 183,043 | 273,878 |
| Business document B (30 pages) | 901,126 | 607,307 | 395,218 | 395,187 | 586,592 |
| Lecture slides (18 pages) | 1,256,699 | 235,868 | 117,563 | 117,563 | 193,380 |
| User manual (67 pages) | 1,852,237 | 1,288,418 | 1,100,150 | 1,100,150 | 1,283,313 |
| Specification (434 pages) | 3,316,157 | 2,958,708 | 2,642,086 | 2,641,414 | 2,846,950 |
| arXiv Attention (15 pages) | 2,215,244 | 335,345 | 275,681 | 274,542 | 215,279 |
| Full CFF embedded (1 page) | 5,216,061 | 7,132 | 7,132 | 7,132 | 346,273 |

strong beat Ghostscript `/ebook` on all five local files. That comparison is
not quite fair in either direction: strong drops the structure tree and font
hinting, and Ghostscript does not carry the structure tree over either.

The arXiv paper is the loss. LaTeX output is full of Type1 fonts and small
Form XObjects, and rebuilding each page, the way Ghostscript does, packs that
shape better than keeping the original objects. Image quality accounts for
part of the gap too.

The full CFF sample is the opposite extreme. A 5.2 MB file with an entire
Harano Aji Mincho embedded for twenty characters subsets down to 7,132 bytes.

The remaining presets, for reference:

| PDF | print | web | archive |
|---|---:|---:|---:|
| Business document A | 285,192 | 274,059 | 271,895 |
| Business document B | 901,126 | 541,825 | 799,781 |
| Lecture slides | 236,376 | 283,158 | 236,804 |
| User manual | 1,335,183 | 1,316,536 | 1,290,002 |
| Specification | 3,316,157 | 3,195,730 | 3,006,194 |
| arXiv Attention | 517,267 | 310,544 | 400,044 |

print grew two of the files, so the input was written back unchanged. CMYK
conversion plus keeping 300 dpi will do that. For print work that is the
correct outcome, just not a smaller file.

Every output passed `qpdf --check`. Extracted text matched the original apart
from whitespace, and renders matched apart from image re-encoding.

## Usage

```
gyuttopdf input.pdf                  # writes input.gyutto.pdf
gyuttopdf --preset strong input.pdf -o output.pdf
gyuttopdf --quality 80 --dpi 150 input.pdf
gyuttopdf --gray input.pdf
gyuttopdf --via-gs input.pdf         # redistill with Ghostscript
gyuttopdf --analyze input.pdf        # size breakdown and a recommendation, no compression
gyuttopdf --best input.pdf           # try a few candidates in parallel, keep the smallest
gyuttopdf --chain gs,strong input.pdf
gyuttopdf --version
gyuttopdf --help
```

If the result would be bigger than the input, you get the input back.
`--allow-larger` overrides that. Encrypted PDFs are refused. So are signed
ones, because processing invalidates the signature, unless you pass `--force`.

Presets first. Individual options override them.

| Preset | Settings |
|---|---|
| `standard` | Default. Quality 80, 150 dpi. Keeps structure, hinting, color, and annotations |
| `strong` | Quality 65, 110 dpi. Also drops the structure tree and hinting |
| `redistill` | strong, plus annotation flattening, JavaScript and attachment removal, and transparency group flattening |
| `print` | Quality 92, 300 dpi. Converts to CMYK, 4:4:4 sampling |
| `web` | Quality 75, 120 dpi. Linearizes, drops JavaScript and attachments |
| `archive` | Quality 90, 300 dpi. Shapes the file toward PDF/A-2b and keeps metadata |

### Options

- `--quality N` / `--dpi N`: JPEG quality and target image resolution (0 dpi means no downscaling)
- `--sampling 444|422|420`: JPEG chroma subsampling (default 420, print and archive use 444)
- `--no-fonts` / `--no-images` / `--no-content`: disable each stage
- `--keep-metadata`: keep `/Metadata`
- `--strip-structure` / `--keep-structure`: drop or keep the structure tree
- `--strip-hinting` / `--keep-hinting`: drop or keep TrueType hinting
- `--gray` / `--rgb` / `--cmyk`: color conversion for images and drawing colors (shadings and patterns are left alone)
- `--strip-annotations`: drop annotations and forms
- `--strip-javascript`: drop JavaScript and dangerous actions (links stay)
- `--strip-attachments`: drop embedded files
- `--flatten`: bake form and annotation appearances into the page
- `--linearize` / `--no-linearize`: linearize or not
- `--pdfa`: shape toward PDF/A-2b (conformance is not guaranteed)
- `--subset pdfa-2b|pdfx-4|pdfua-1`: shape toward a subset standard (conformance is not guaranteed)
- `--compat 1.4|1.5|1.6|1.7|2.0`: output PDF version (1.4 disables object streams)
- `--target any|acrobat|sumatra|pdfjs|pdfium`: target viewer
- `--brotli` / `--no-brotli`: compress with BrotliDecode or not (a PDF 2.0 extension that few viewers can read)
- `--inline-forms` / `--no-inline-forms`: inline Form XObjects used only once (on by default)
- `--aggressive`: also flatten transparency groups (compositing of overlapping translucent elements may change)
- `--via-gs`: redistill with an installed Ghostscript (structure and annotations are lost)
- `--analyze`: report the stream breakdown, effective image DPI, constraints, and a recommendation without compressing
- `--best` / `--best=all`: narrow the candidates by analysis (or try all five with `--best=all`), run them in parallel, and keep the smallest result (color conversion options carry over)
- `--chain C`: run stages in sequence, such as `gs,strong` or `strong,gs` (stages are `standard|strong|redistill|gs`)
- `--gs-path PATH`: Ghostscript executable (default: the `GYUTTOPDF_GS` environment variable, then `gs` on PATH, then `gswin64c` and `gswin32c` on Windows)
- `--strict`: stop with an error when a conversion would lose information
- `--allow-larger`: write the output even when it is larger than the input
- `--force`: process signed PDFs anyway (the signature becomes invalid)

Combinations get validated. Two color conversions at once, paired flags
together, `--flatten` with `--strip-annotations`, pdfua-1 with structure
removal, a `--compat` level that clashes with pdfa-2b, pdfx-4, or pdfua-1, a
subset with `--brotli`, `--brotli` aimed at a viewer that cannot read it,
`--aggressive` with `--no-inline-forms`, `--via-gs` with `--pdfa`, `--subset`,
or annotation and JavaScript options: all errors, before anything is written.

Losses print as warnings. Dropping the structure tree, converting color,
removing annotations, JavaScript, or attachments, flattening forms, removing a
subset conformance claim, converting BrotliDecode input back to Flate, writing
the input back because nothing shrank. `--strict` turns any of those into a
stop.

## Where the bytes go

Fonts, usually. Embedded TrueType in Type0 / CIDFontType2 with Identity-H or
Identity-V encoding gets subset by collecting the CIDs that drawing commands
actually use, across pages, Form XObjects, annotation appearances, and Type3
CharProcs. `subsetter` (from Typst, MIT OR Apache-2.0) removes the unused
glyphs. Page CIDs do not change. `/CIDToGIDMap` is rebuilt to match.

Simple fonts took extra work. Office PDFs share one FontFile2 between a CID
font and a simple WinAnsi font, so the simple font has to become Type0 first
or the shared file cannot be touched at all. Several subsets of the same font
merge into one font holding the union of the glyphs. Microsoft Print to PDF
writes DescendantFonts and FontDescriptor as direct dictionaries instead of
indirect objects, which broke subsetting entirely until those got promoted
first. That one bug cost more size than most features saved.

Raw CFF (CIDFontType0) subsets by rebuilding the charset and FDSelect around
the used glyphs. Embedded Type1 converts to CFF (Type1C) with only the used
glyphs, decryption and CharString conversion included, all written from
scratch. AcroForm fonts keep the ASCII range and whatever values are already
in the fields. Japanese text typed into a form afterward may miss glyphs.

Form XObjects used exactly once get inlined into the caller, resource names
remapped. Transparency groups need the caller's alpha multiplied into the
ExtGState entries inside. Isolated and knockout groups, layers, patterns,
soft masks, annotation appearances, and forms used more than once stay put.
`--aggressive` flattens groups anyway and accepts that overlapping translucent
elements may composite differently.

Images: DCTDecode streams get unwrapped before re-encoding, which strips the
`[FlateDecode DCTDecode]` double wrapping PowerPoint produces. Display size
comes from the CTM, and that plus the target DPI decides downscaling. Raw
Flate pixels turn into JPEG only when the color count says photograph.
Diagrams with few colors stay Flate and only shrink when downscaling is
possible. ICCBased, Indexed, CMYK, CalGray, and CalRGB all work, with ICC
profiles dropped and colors read as sRGB device colors. Component depths of
1, 2, 4, and 16 bits get expanded. An SMask blocks downscaling unless the
mask scales by the same factor.

Content streams get shorter in small ways. RGB grays fold from `sc`/`SC` to
`g`/`G`, with the original color space restored when a non-gray color shows
up, because `g` changes the color space. Rectangles drawn as `m l l l h`
become `re`. Numbers round to four decimal places. Then the rewritten stream
is read back and compared operator by operator against the original. A
mismatch means the stream stays untouched.

The rest is housekeeping. `/Metadata` and `/PieceInfo` come out of every
dictionary, `/Thumb` out of pages, unless `--keep-metadata` says otherwise.
Annotations, JavaScript, and attachments can go. Link actions like `/GoTo`
and `/URI` stay. Form and annotation appearances can bake into the page.
Color converts between grayscale, RGB, and CMYK with plain formulas and no
ICC profiles, and shadings and patterns are left alone. PDF/A shaping adds an
output intent with a generated sRGB ICC profile and XMP pdfaid entries,
removes JavaScript and attachments, and lists fonts that are not embedded.
Input version and subset conformance claims get reported, claims the output
does not make come out of the XMP, and BrotliDecode input converts back to
Flate even when that grows the file. Streams recompress with Flate at the
strongest level, or Brotli quality 9 under `--brotli`. Identical objects
merge, `/W` arrays and ToUnicode CMaps compact, unused objects drop, and the
xref stream, which lopdf writes uncompressed, gets compressed afterward.

Two opt-in steps deserve their warnings. `--strip-structure` removes the
structure tree, and read-aloud information goes with it. `--strip-hinting`
removes TrueType hinting. Windows Japanese fonts shrink a lot. Small text can
look thinner.

## Limits

Encrypted PDFs: no. Signed PDFs only with `--force`, signature invalid after.

JPEG 2000, JBIG2, and CCITT images, CMYK JPEGs, and Lab images pass through
untouched, including when converting down to an older PDF version, which
prints a warning. WebP, AVIF, and JPEG XL are not in the PDF standard, so
they are not used. Simple fonts in MacExpertEncoding or PDFDocEncoding, and
fonts whose codes cannot be mapped to glyphs, get skipped along with any
FontFile2 they share. CFF that is not CID-keyed, or has a predefined charset,
does not subset.

PDF/A, PDF/X, and PDF/UA support is shaping plus notes. Conformance is not
guaranteed. PDF/X and PDF/UA mostly mean keeping color and structure and
saying so. Output intents and tagging go unvalidated.

BrotliDecode is a PDF 2.0 extension. Acrobat, PDF.js, and PDFium at default
settings cannot open those files. SumatraPDF, MuPDF-based viewers, and
Ghostscript can.

No zopfli. Slow, and the saving did not justify it.

Dictionaries and fonts never get rebuilt from scratch here. That is
redistillation, and `--via-gs` exists for it. Ghostscript is not bundled and
none of its code is used. The installed executable runs as an external
program. Scoop creates a `gs` shim, the official installer provides
`gswin64c`, and the lookup order covers both.

## License

MIT for the tool itself. Direct dependencies, all permissive:

- `lopdf` 0.48.0 — MIT
- `subsetter` 0.2.6 — MIT OR Apache-2.0
- `image` 0.25.10 — MIT OR Apache-2.0
- `flate2` 1.2.0 — MIT OR Apache-2.0
- `jpeg-encoder` 0.7.1 — (MIT OR Apache-2.0) AND IJG
- `brotli` 9.1.6 — BSD-3-Clause AND MIT

I checked all 117 transitive dependencies too. None forces GPL or AGPL.
`r-efi` offers MIT OR Apache-2.0 OR LGPL-2.1-or-later, so the MIT side is
available. Ghostscript is AGPLv3, is not bundled, and contributes no code.
The glyph name table came from the Adobe Glyph List, BSD licensed.

Source files stay under 550 lines each after `cargo fmt`.
`cargo clippy --release --all-targets -- -D warnings` passes, and so does
`cargo test --release`.
