# Contributing

Bug reports are welcome, and they help decide what to work on next. Please
include the command that was run, the expected result, and the actual result.
A small PDF file that reproduces the problem is more useful than a long
description. If the file contains private information, do not attach it.
Instead, name the application that produced it and the export settings that
were used. The output of `gyuttopdf --analyze` for the input file is also
helpful.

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

Source files should remain within 550 lines after `cargo fmt` is applied.
When a change would exceed this limit, split the file along the existing
module boundaries.

## Requirements

A conversion that cannot be done equivalently is skipped and reported. It is
never applied without notice. New optimizations follow the same rule. When
equivalence is uncertain, skip the object and add a note explaining the
reason.

Conversions that lose information produce warnings, and `--strict` stops
processing when they occur.

Dependencies must remain permissively licensed. Ghostscript is used only as an
external program, and none of its code is included. JPEG 2000 and JBIG2
support is out of scope, so pull requests adding either will not be merged.

## Pull requests

Please limit each pull request to one change. Describe what the change does
and how it was checked. For compression changes, include the sizes before and
after the change for at least one real PDF file. Confirm that the output
passes `qpdf --check` and renders the same as the input, apart from
differences caused by image re-encoding.
