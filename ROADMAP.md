# Roadmap

This document records what is planned, what is known to be incomplete, and
what has been decided against. Items move to the issue tracker when work on
them starts.

## Planned

- `--target-size`: search quality and resolution so the output fits a given
  size limit, reusing the trial machinery behind `--best`. The search
  covers quality and resolution only, with a quality and resolution floor
  so the output stays readable. Behavior when the target is unreachable
  and when the input already fits must be decided before implementation.
- Multiple input files: process several files, or a directory, in one run
  without changing the single-file behavior.
- English source comments: translate the comments in `src/` to English in
  the single shared source tree. The README stays in English and Japanese
  versions, and CONTRIBUTING stays in English.
- CLI message languages: English by default, Japanese when requested.
  The language is selected only by `--lang` or the `GYUTTOPDF_LANG`
  environment variable. Locale detection is not used, and with neither
  setting the output is English. Messages carry IDs with English and
  Japanese tables held in the code, not in external files, and no new
  dependency is added for this. Format placeholders are positional so that
  word order can differ between languages. Numbers and the keys and values
  of `--analyze --json` do not change with the language.

## Known gaps

Each gap states its status: planned fix, accepted limitation, or
decision pending.

- Pattern color conversion (planned fix): shading color conversion is implemented, but
  tiling and shading patterns are still left unchanged by `--gray`,
  `--rgb`, `--cmyk`, and `--mono`.
- CMYK JPEG (verification task): the code checks the Adobe APP14 transform before converting,
  but this path has not been confirmed against a real CMYK JPEG file yet.
- Encrypted PDFs (decided): decryption removes encryption and permission
  restrictions, so it produces a warning and `--strict` stops. This is
  intended. Passing the password on the command line leaves it in shell
  history and process listings, and `--best` passes it to child processes
  the same way. A `--password-env` option is planned.
- Output self-verification scope (planned fix): with Brotli output the text comparison
  is skipped, and with `--flatten` only a shortened text is treated as a
  failure. Missing images, colors, or annotations are not detected.
- Decompression limits (planned fix, first priority): for multi-filter streams and streams with
  `DecodeParms`, the size limit is checked after full decompression
  instead of during it. The cap must apply at each filter stage,
  including predictor expansion, object streams, and xref streams.
- `--best` memory use (planned fix): candidates run in parallel child
  processes, and the image memory budget applies per process, so total
  memory use grows with the number of candidates. Limiting parallelism
  for large inputs is planned.

## Decided against

- JPEG 2000 and JBIG2 decoding and re-encoding. Existing high-efficiency
  compression would often be made worse, and the formats stay out of scope.
- Dense CID remapping for subset fonts. Sparse maps compress well in our judgment, and
  remapping would require rewriting content strings, ToUnicode maps, and
  width arrays.
- Dropping embedded standard 14 fonts. Matching metrics and encodings is a
  precondition, and rendering would become environment-dependent.
- ICC-based color management. It does not improve compression, and the
  current simple conversions warn when information is lost.
- Merging `TJ` operators and converting `Tm` to `Td`. Accumulated error
  and text-extraction effects need care that cheaper cleanups do not.
- Grouping object streams by dictionary kind and optimizing the xref `/W`
  array. The gain is small in our judgment and the save path is risky to change.
- Removing GSUB, GPOS, and GDEF font tables. Form fields filled in later
  can need shaping, which conflicts with keeping form fonts intact.
- Flattening optional content layers, and removing hidden layers or
  invisible text. The information loss is large.
- Visual quality checks by rendering. This adds a rendering dependency. Verification belongs in maintainer
  testing instead.
- Quality-constrained candidate selection for `--best`. The selection
  criterion is size, and that is stated in the warning.
- Conformance verification for PDF/A, PDF/X, and PDF/UA. The tool shapes
  output toward these subsets and says so. It does not guarantee
  conformance.

## Deferred pending measurement

These items are not decided against. Each needs a measurement or a review
before it can move to Planned or Decided against.

- zopfli, by default or behind a slow option. Revisit when stream
  recompression dominates the remaining size in `--analyze` output.
- Replacing the DEFLATE implementation with libdeflate. PNG predictor
  selection is implemented. A new dependency still needs license and
  maintenance review.
- Cropping images to their visible region. Revisit when `--analyze`
  shows a low visible ratio on real files. Shared images need union or
  duplication handling.
