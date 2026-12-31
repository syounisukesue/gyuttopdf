# Test fixtures

Every PDF in this directory is synthetic. Each file imitates the shape of a
kind of real document, but no real document was copied and no personal or
company information is included. The metadata carries only a generic title
and the name of the generator. Author names, dates, and document IDs are
omitted.

`generate_fixtures.py` rebuilds all fixtures with the Python standard
library only, so anyone can check where the files came from. The single
exception is `encrypted-empty-user-password.pdf`, which needs an encryption
writer and is produced with qpdf when qpdf is available.

## Document shapes

| File | Imitates | What it checks |
|---|---|---|
| `business-document.pdf` | Office report with a table | Text, rules, unused resources |
| `lecture-slides.pdf` | Slide deck with a background and an image | Image downsampling and re-encoding |
| `manual.pdf` | Multi-page manual | Repeated text across pages |
| `specification.pdf` | Long specification | Many pages of dense text |
| `latex-paper.pdf` | LaTeX paper | Two columns, Type1 fonts, fine rules |
| `print-to-pdf.pdf` | Print-to-PDF driver output | Inline font descriptor dictionaries |
| `scanned-document.pdf` | Scanned page | 1-bit DeviceGray image |
| `photo-image.pdf` | Page with a photograph | JPEG re-encoding of a smooth image |
| `form-fields.pdf` | Fillable form | Widgets with and without appearance streams |
| `annotations.pdf` | Annotated page | Appearance stream inheriting page resources |
| `structured.pdf` | Tagged PDF | Structure tree, MCID marked content in a Form |
| `signed.pdf` | Signed PDF | Refusal without `--force` |
| `javascript-and-attachment.pdf` | Script and embedded file | OpenAction JavaScript and EmbeddedFiles removal |
| `reused-form-xobject.pdf` | Form XObject used twice | A reused form is kept, not inlined |
| `cmyk-jpeg.pdf` | CMYK JPEG images | Adobe APP14 transform 0 and 2 both decode to the known red, not cyan |
| `encrypted-empty-user-password.pdf` | Permission-restricted PDF | Empty user password handling and its warning |

## Regression cases

| File | Case |
|---|---|
| `regression-small-cm.pdf` | A small `cm` matrix must not round to zero |
| `regression-rotate-zero.pdf` | Page `/Rotate 0` under a rotated parent `Pages` node |
| `regression-named-colorspace-image.pdf` | Image dictionary naming its color space, `/ColorSpace /CS1` |
| `regression-pattern-content.pdf` | Tiling pattern without its own `Resources` |
| `regression-inline-javascript-next.pdf` | JavaScript under an inline action `/Next` chain |

## Checking a change

Run the unit tests and the linter first.

```
cargo test --release
cargo clippy --release --all-targets -- -D warnings
```

Then compress the fixtures and check the outputs. For each fixture except
`signed.pdf`, which must be refused without `--force`, the output must pass
`qpdf --check`, and the extracted text must match the input apart from
whitespace differences:

```
for f in tests/fixtures/*.pdf; do
  ./target/release/gyuttopdf --preset strong -o /tmp/out.pdf "$f"
  qpdf --check /tmp/out.pdf
  diff <(pdftotext "$f" - | tr -d '[:space:]') \
       <(pdftotext /tmp/out.pdf - | tr -d '[:space:]')
done
```

Record the sizes before and after. A fixture that stops shrinking, or an
output that fails either check, is a regression. Do not add real documents
to this directory. Add a synthetic fixture instead, and extend
`generate_fixtures.py` so the file can be rebuilt.
