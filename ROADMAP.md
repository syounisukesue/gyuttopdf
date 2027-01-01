# Roadmap

This document records what is planned, what is known to be incomplete, and
what has been decided against. Items move to the issue tracker when work on
them starts.

## Planned

- `--target-size` (low priority): search quality and resolution so the
  output fits a given size limit, reusing the trial machinery behind
  `--best`. The search covers quality and resolution only. Structure,
  annotations, and other content decisions stay with the user through the
  existing options, and the search does not drop them to reach the target.
  A quality and resolution floor keeps the output readable. The starting
  point comes from the `--analyze` prediction so that few trials are
  needed, because the result depends on image content and cannot be
  predicted exactly. Behavior when the target is unreachable and when the
  input already fits must be decided before implementation.
## Known gaps

Each gap states its status: planned fix, accepted limitation, or
decision pending.

- Encrypted PDFs (decided): decryption removes encryption and permission
  restrictions, so it produces a warning and `--strict` stops. This is
  intended. `--password-env NAME` reads the password from an environment
  variable so it stays out of shell history and process listings, and
  `--best` and `--chain` pass only the variable name to child processes.
- `--best` memory use (accepted limitation): candidates run in parallel
  child processes, and the image memory budget applies per process.
  Parallelism is limited by input size: at most 3 trials at once, 2 above
  8 MiB of input, and 1 above 32 MiB.

- Unused-resource pruning coverage (not yet observed): reference
  collection covers annotation appearances, pattern content streams,
  default appearance strings, transparency groups, soft-mask forms, and
  Type3 character procedures, and a page is skipped when a reference
  cannot be resolved. A reference shape outside this collection could
  still make pruning remove a resource that is in use. No such input has
  been found. Reports with a reproducing file are welcome.
- Self-verification image counting (not yet observed): images are
  counted by draw operations, not by resource entries, so pruning unused
  images and merging shared resources do not lower the count. A sharing
  shape that still miscounts would discard a valid output and write the
  input instead. No such input has been found.

## Decided against

- Replacing the DEFLATE implementation with libdeflate, and making the
  `flate2` backend selectable. libdeflate is MIT and maintained, and the
  Rust binding `libdeflater` is Apache-2.0, but it is not a `flate2`
  backend, so adopting it means a second compression path plus a C build.
  The backend is fixed to `zlib-rs` instead: it is a Rust implementation,
  so no C build is added. Measured on the 21 synthetic fixtures with the
  `strong` preset in January 2027, total output was 32,091 bytes with
  `zlib-rs` against 32,138 bytes with the previous default
  `miniz_oxide`, a difference of 47 bytes (0.15%). The fixtures are
  small, so the timing difference was within noise. A selectable backend
  would add an option for a difference of this size, which is not worth
  the surface. Most of a PDF's size is image data that is already
  compressed, so the DEFLATE choice affects only the remaining streams.
- Multiple input files in one run. A shell loop already covers this.
  Built-in batch processing would fix the output naming, name collisions,
  recursion, and partial-failure behavior in this tool, which reduces the
  caller's freedom to choose them. The tool reads one file and writes one
  file.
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

- Cropping images to their visible region. Limiting this to images
  drawn exactly once removes the shared-image problem, but the safe
  subset is still narrow: axis-aligned placement without rotation or
  skew, no clip path other than the page box, no soft mask (or a soft
  mask cropped identically), and a content-stream rewrite of the
  placement matrix that matches the cropped pixels. `--analyze` reports
  the visible ratio against the page box only, not against clip paths,
  so the gain cannot be estimated from current output. Revisit when
  real files show a low visible ratio and the placement tracking can be
  shared with the existing image sizing code.
