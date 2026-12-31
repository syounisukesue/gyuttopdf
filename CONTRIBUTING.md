# Contributing

Bug reports are welcome, and they help decide what to work on next. Please
include the command you ran, the expected result, and the actual result.
A small PDF file that reproduces the problem is more useful than a long
description. If the file contains private information, do not attach it.
Instead, name the application that produced it and the export settings.
The output of `gyuttopdf --analyze` for the input file is also helpful.

Unexpected compression results should also be reported as bugs. This includes
files that become larger, fonts that lose glyphs, and pages that render
differently after processing.

## Building

```
cargo build --release
cargo test --release
cargo clippy --release --all-targets -- -D warnings
cargo fmt --check
```

Source files must remain within 550 lines after `cargo fmt` is applied.
If a change exceeds this limit, split the file along the existing
module boundaries.

## Testing

Synthetic test PDFs live in `tests/fixtures/`. They imitate the shapes of
real documents without containing any, so they can be shared freely.
`tests/fixtures/README.md` lists what each file checks and how to verify a
change against them: compress each fixture, confirm that the output passes
`qpdf --check`, and confirm that the extracted text matches the input apart
from whitespace. Record the sizes before and after.

Do not add real documents as fixtures. Add a synthetic one instead, and
extend `tests/fixtures/generate_fixtures.py` so it can be rebuilt.

Python scripts are checked with Ruff and Ty. Before submitting a change to
one, run:

```
ruff check tests/fixtures/generate_fixtures.py
ruff format --check tests/fixtures/generate_fixtures.py
ty check tests/fixtures/generate_fixtures.py
```

All three must pass without findings. Regenerate the fixtures afterward
and confirm that the PDFs are unchanged, apart from
`encrypted-empty-user-password.pdf`, whose encryption data differs on each
run.

## Writing

Issues, pull requests, discussions, and documents follow the same structure.
State the problem or the change first. Then give the reproduction or the
evidence, and end with the expected result or the fix. Keep one topic per
issue and per pull request.

Write in American English. Keep sentences short, use active voice, and state
numbers, versions, and conditions exactly. Do not state a result that was
not measured. Headings must not claim more than the text below them.

The maintainer proofreads every public text before it is merged or posted:
README, CONTRIBUTING, ROADMAP, fixture documentation, issues, pull
requests, and discussions. Expect edits for structure and wording.

## Requirements

A conversion that cannot be done equivalently is skipped and reported. It is
never applied without notice. New optimizations follow the same rule. When
equivalence is uncertain, skip the object and add a note explaining the
reason.

Conversions that lose information produce warnings, and `--strict` stops
processing when they occur.

Dependencies must remain permissively licensed. Ghostscript is used only as an
external program, and none of its code is included. JPEG 2000 and JBIG2
support is out of scope, so the maintainer will not merge a pull request that adds either format.

## Pull requests

Please limit each pull request to one change. Describe what the change does
and how you checked it. For compression changes, include the sizes before and
after the change on the synthetic fixtures. Make sure that the output passes
`qpdf --check` and that the extracted text matches the input apart from
whitespace.

Testing against real PDF files is the maintainer's responsibility. Do not
attach real documents to issues or pull requests, and do not add them as
fixtures. The maintainer checks changes against real files separately and
reports the result on the pull request.
