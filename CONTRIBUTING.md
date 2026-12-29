# Contributing

Bug reports first, because they shape everything else here.

Include the command you ran. Say what you expected and what happened instead.
A small PDF that reproduces the problem beats a long description. If the file
has anything private in it, do not attach it. Name the application that made
it and the export settings instead. The output of `gyuttopdf --analyze` on the
input helps either way.

Odd compression results count as bugs too. A file that grows, a font that
loses glyphs, a page that renders differently after processing: report those
the same way.

## Building

```
cargo build --release
cargo test --release
cargo clippy --release --all-targets -- -D warnings
cargo fmt --check
```

Source files stay within 550 lines after `cargo fmt`. When a change pushes a
file past that, split it along the module boundaries that are already there.

## Rules I am not flexible about

A conversion that cannot be done equivalently gets skipped and reported. It
never gets applied quietly. New optimizations follow the same rule: unsure
means skip the object and add a note.

Losses warn. `--strict` stops on them.

Dependencies stay permissively licensed. Ghostscript runs as an external
program only, and none of its code goes in. JPEG 2000 and JBIG2 support is
out of scope, so pull requests adding either will not land.

## Pull requests

One change per pull request. Describe what it does and how you checked it.
Compression changes need before and after sizes on at least one real PDF.
Confirm the output passes `qpdf --check` and renders the same, image
re-encoding aside.
