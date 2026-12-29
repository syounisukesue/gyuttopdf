# gyuttopdf

PDFを小さくするCLI。Rust製で、単一バイナリー。

[English](README.md)

Ghostscriptを自前実装で抜いたというZenn記事を読んで、同じ手法でCLIを作ったら
どこまでいけるか試したのが始まり。
記事は「[【PDF圧縮】約40年続く業界標準Ghostscriptを、Rust 自前実装で抜いた話](https://zenn.dev/ikora/articles/b50ca6275eddc9)」。
記事のKarui本体はOSSではない。手法だけ借りて、コードは自分で書いた。
依存はすべて許諾ライセンスのものを使っている。

Ghostscriptとの違いは作り方にある。Ghostscriptはページを解釈して文書を作り直す。
こちらは元のオブジェクトを保ったまま縮めるので、構造ツリーや注釈、フォームが残る。
代わり、等価に変換できないものは無理にやらず、注記を出して見送る。
Ghostscriptを使わない制限もなかったので、再蒸留が要る場面では
`--via-gs` でインストール済みのGhostscriptへ渡せる。
`--chain gs,strong` のように両方を続けてかけることもできる。

## 実測

2026-12-27に、手元のPDF5件とarXivのAttention論文、実証用サンプルで測った。単位はバイト。

| PDF | 元 | standard | strong | redistill | gs /ebook |
|---|---:|---:|---:|---:|---:|
| 業務文書A（9ページ） | 444,678 | 270,918 | 183,043 | 183,043 | 273,878 |
| 業務文書B（30ページ） | 901,126 | 607,307 | 395,218 | 395,187 | 586,592 |
| 講義資料（18ページ） | 1,256,699 | 235,868 | 117,563 | 117,563 | 193,380 |
| 取扱説明書（67ページ） | 1,852,237 | 1,288,418 | 1,100,150 | 1,100,150 | 1,283,313 |
| 規格書（434ページ） | 3,316,157 | 2,958,708 | 2,642,086 | 2,641,414 | 2,846,950 |
| arXiv Attention（15ページ） | 2,215,244 | 335,345 | 275,681 | 274,542 | 215,279 |
| CFF丸ごと埋め込み（1ページ） | 5,216,061 | 7,132 | 7,132 | 7,132 | 346,273 |

strongでは実PDF5件すべてGhostscript `/ebook` より小さくなった。
ただ、この比較はどちらにも少し不公平で、strongは構造ツリーとヒンティングを落としているし、
Ghostscriptも構造ツリーを持ち越さない。

負けたのはarXiv論文。LaTeXの出力はType1フォントと細かいForm XObjectが多く、
ページを作り直すGhostscriptの方がこの形を詰められる。画像品質の差も一部ある。

逆の極端がCFF丸ごと埋め込みのサンプルで、20文字のために原ノ味明朝を丸ごと
埋め込んだ5.2MBが、サブセット化で7,132バイトになった。

他のプリセットは参考まで。

| PDF | print | web | archive |
|---|---:|---:|---:|
| 業務文書A | 285,192 | 274,059 | 271,895 |
| 業務文書B | 901,126 | 541,825 | 799,781 |
| 講義資料 | 236,376 | 283,158 | 236,804 |
| 取扱説明書 | 1,335,183 | 1,316,536 | 1,290,002 |
| 規格書 | 3,316,157 | 3,195,730 | 3,006,194 |
| arXiv Attention | 517,267 | 310,544 | 400,044 |

printでは2件が元より大きくなり、入力をそのまま書いた。
CMYK化して300dpiを保てばそうなる。印刷用途では正しい挙動で、小さくはならない。

出力は全件 `qpdf --check` を通り、抽出テキストは空白を除いて元と一致した。
レンダリングも、画像再エンコード由来の差以外は一致している。

## 使い方

```
gyuttopdf 入力.pdf                 # 入力.gyutto.pdf ができる
gyuttopdf --preset strong 入力.pdf -o 出力.pdf
gyuttopdf --quality 80 --dpi 150 入力.pdf
gyuttopdf --gray 入力.pdf
gyuttopdf --via-gs 入力.pdf        # Ghostscriptで再蒸留
gyuttopdf --analyze 入力.pdf       # 圧縮せず容量内訳と推奨手段を診断
gyuttopdf --best 入力.pdf          # 解析＋並列試行で最小サイズを自動採用
gyuttopdf --chain gs,strong 入力.pdf
gyuttopdf --version
gyuttopdf --help
```

出力が入力より大きくなる場合は入力をそのまま書く。`--allow-larger` で強制できる。
暗号化PDFは対象外。署名付きPDFも、署名が無効になるので既定では断る。
`--force` を付けた場合だけ処理する。

プリセットは次のとおり。個別オプションが優先する。

| プリセット | 内容 |
|---|---|
| `standard` | 既定。品質80、150dpi。構造・ヒンティング・色・注釈は保つ |
| `strong` | 品質65、110dpi。構造ツリーとヒンティングも落とす |
| `redistill` | strong＋注釈の焼き込み＋JavaScript・添付の除去＋透明度グループも畳む |
| `print` | 品質92、300dpi。CMYK化、サンプリング444 |
| `web` | 品質75、120dpi。線形化し、JavaScriptと添付を落とす |
| `archive` | 品質90、300dpi。PDF/A-2b寄りに整形し、メタデータを保つ |

### オプション

- `--quality N` / `--dpi N`: JPEG品質と画像の目標解像度（dpiは0で縮小なし）
- `--sampling 444|422|420`: JPEGの色差サンプリング（既定420、printとarchiveは444）
- `--no-fonts` / `--no-images` / `--no-content`: 各処理を止める
- `--keep-metadata`: `/Metadata` を残す
- `--strip-structure` / `--keep-structure`: 構造ツリーを落とす／保つ
- `--strip-hinting` / `--keep-hinting`: TrueTypeのヒンティングを落とす／保つ
- `--gray` / `--rgb` / `--cmyk`: 色変換（画像と描画色。シェーディングとパターンは対象外）
- `--strip-annotations`: 注釈とフォームを落とす
- `--strip-javascript`: JavaScriptと危険なアクションを落とす（リンクは残る）
- `--strip-attachments`: 添付ファイルを落とす
- `--flatten`: フォームと注釈の外観をページへ焼き込む
- `--linearize` / `--no-linearize`: 線形化する／しない
- `--pdfa`: PDF/A-2b寄りに整形する（適合の保証はない）
- `--subset pdfa-2b|pdfx-4|pdfua-1`: サブセット向けに整形する（適合の保証はない）
- `--compat 1.4|1.5|1.6|1.7|2.0`: 出力するPDF版（1.4ではオブジェクトストリームなし）
- `--target any|acrobat|sumatra|pdfjs|pdfium`: 対象ビューアー
- `--brotli` / `--no-brotli`: BrotliDecodeで圧縮する／しない（PDF 2.0拡張。読めるビューアーが限られる）
- `--inline-forms` / `--no-inline-forms`: 1回だけ使われるForm XObjectを展開する／しない（既定で展開）
- `--aggressive`: 透明度グループも畳む（半透明の重なり合成が変わる場合がある）
- `--via-gs`: インストール済みGhostscriptで再蒸留する（構造や注釈は失われる）
- `--analyze`: 圧縮せずにストリーム内訳・実効DPI・制約・推奨手段を表示する
- `--best` / `--best=all`: 解析で候補を絞って（`--best=all` は5候補すべて）並列試行し、最小の結果を採用する（`--gray` 等の色変換も引き継ぐ）
- `--chain C`: `gs,strong` や `strong,gs` のように多段組み合わせ圧縮を実行する（段は `standard|strong|redistill|gs`）
- `--gs-path PATH`: Ghostscriptの実行ファイル（既定は環境変数 `GYUTTOPDF_GS`、次にPATH上の `gs`、Windowsでは `gswin64c`、`gswin32c` の順）
- `--strict`: 警告になる変換がある場合はエラーで止める
- `--allow-larger`: 出力が入力より大きくてもそのまま書く
- `--force`: 署名付きPDFでも処理する（署名は無効になる）

組み合わせは検証する。色変換の複数指定、対になるフラグの同時指定、
`--flatten` と `--strip-annotations`、pdfua-1と構造ツリー除去、
pdfa-2b／pdfx-4／pdfua-1と合わない `--compat`、サブセットと `--brotli`、
Brotliを読めない対象ビューアーと `--brotli`、`--aggressive` と `--no-inline-forms`、
`--via-gs` と `--pdfa`／`--subset`／注釈・JavaScriptの扱いの指定は、
書き出す前にエラーで止まる。

失われるものは警告に出る。構造ツリーの除去、色変換、注釈・JavaScript・添付の除去、
フォームの焼き込み、サブセット適合宣言の除去、BrotliDecode入力のFlate化、
縮まなかった場合の入力そのままの書き出しが対象。`--strict` ではエラーで止まる。

## どこが縮むのか

まずフォント。Type0 / CIDFontType2 / Identity-H・V の埋め込みTrueTypeについて、
ページ、Form XObject、注釈外観、Type3 CharProcs の描画コマンドから使用CIDを集め、
使われていないグリフを `subsetter`（typst、MIT OR Apache-2.0）で削る。
ページ側のCIDは変えず、`/CIDToGIDMap` を作り直す。

単純フォントは手間がかかった。Office系PDFではCIDフォントと単純フォントが
同じFontFile2を共有するので、単純フォントを先にType0へ変換しないと
共有ファイルに触れない。同じフォントのサブセットが複数あれば、
グリフの和集合で1つに統合する。Microsoft Print To PDF のように
DescendantFontsやFontDescriptorが直接辞書で書かれているPDFは、
間接オブジェクトへ昇格させるまでサブセット化が丸ごと効かなかった。
この不具合1件で失っていた容量は、たいていの機能で稼ぐ分より大きかった。

素のCFF（CIDFontType0）は、使用グリフだけ残してcharsetとFDSelectを作り直す。
埋め込みType1は使用グリフだけ残してCFF（Type1C）へ変換する。
eexecとCharStringsの復号からType2 CharString変換、CFF構築まで自前実装。
AcroFormのフォントはASCII範囲と既存の入力値だけ残すので、
あとから日本語を入力するとグリフが欠ける場合がある。

1回だけ使われるForm XObjectは呼び出し側へ展開し、資源名を付け替える。
透明度グループでは、呼び出し側のアルファを内部のExtGStateへ掛け直す必要がある。
isolated／knockoutのグループ、レイヤー、パターン、ソフトマスク、注釈外観、
複数回使われるFormは見送る。`--aggressive` ではグループも畳むが、
半透明の重なり合成が変わる場合がある。

画像は、DCTDecodeを剥がしてから再エンコードする。PowerPoint由来の
`[FlateDecode DCTDecode]` 二重ラップがここで外れる。表示サイズはCTMから計算し、
目標DPIと合わせて縮小を決める。Flateの生画素は、色数が多く写真らしいものだけ
JPEG化する。色数の少ない図表はFlateのまま、縮小できる場合だけ再符号化する。
ICCBased、Indexed、CMYK、CalGray、CalRGBも対象で、ICCプロファイルは落として
sRGB前提のDevice系にする。1、2、4、16bitも展開して扱う。
SMaskがある画像は、マスクも同じ倍率で縮小できる場合だけ縮小する。

描画コマンドは細かく短くなる。DeviceRGBでR=G=Bの `sc`／`SC` は `g`／`G` に畳む。
`g` は色空間を変えるので、灰色でない色が来たら元の指定を出し直す。
軸平行矩形の `m l l l h` は `re` にする。実数は小数4桁に丸める。
書き直した結果は読み戻して演算子列を元のものと比べ、合わないストリームは触らない。

残りは整理の類い。全辞書から `/Metadata` と `/PieceInfo` を、ページから `/Thumb` を落とす。
`--keep-metadata` で `/Metadata` は残せる。注釈、JavaScript、添付の除去と、
フォーム・注釈外観の焼き込みもできる。リンクの `/GoTo`・`/URI` は残る。
色変換はグレー、RGB、CMYKの相互変換で、ICCなしの単純変換。
シェーディングとパターンは対象外。PDF/A寄りの整形では、出力インテント
（sRGB ICCプロファイルは自前生成）とXMPのpdfaidを付け、JavaScriptや添付を落とし、
未埋め込みフォントを列挙する。入力の版とサブセット適合の主張は検出して表示し、
出力側で主張しない適合宣言はXMPから外す。BrotliDecodeの入力はFlateへ戻す。
膨らんでも書く。ストリームはFlate最強で圧縮し直し、`--brotli` ではBrotli品質9を使う。
同一内容のオブジェクトは統合し、幅配列 `/W` とToUnicode CMapを圧縮し、
不要オブジェクトを捨て、オブジェクトストリームとxrefストリームで書く。
lopdfが無圧縮で書くxrefストリームは後段で圧縮する。

明示指定の強い処理が2つある。`--strip-structure` は構造ツリーを落とす。
読み上げ情報が消える。`--strip-hinting` はTrueTypeのヒンティングを落とす。
Windows系日本語フォントでは大きく効くが、小さい文字が細くなる場合がある。

## 対応範囲と、やっていないこと

暗号化PDFは対象外。署名付きは `--force` の場合だけ処理でき、署名は無効になる。

JPEG 2000、JBIG2、CCITT画像、CMYKのJPEG、Lab画像は触らない。
版を下げる変換でも残り、警告する。WebP、AVIF、JPEG XLはPDF規格にないので使わない。
MacExpertEncoding／PDFDocEncodingの単純フォントと、グリフを特定できないコードを
含むフォントは変換を見送り、共有するFontFile2にも触らない。
CID-keyedでないCFFと、定義済みcharsetのCFFはサブセット化しない。

PDF/A、PDF/X、PDF/UAは整形と注記までで、適合の保証はない。
PDF/XとPDF/UAは色と構造の保持と注記が中心で、出力インテントやタグ付けは検証しない。

BrotliDecodeはPDF 2.0拡張で、Acrobat、PDF.js、PDFiumの既定では開けない。
SumatraPDFとMuPDF系、Ghostscript系では読める。

zopfliは入れていない。遅い割に縮まなかった。

辞書やフォントの作り直しはしない。それが再蒸留で、必要な場合は `--via-gs` を使う。
Ghostscript本体は同梱せず、コードも使っていない。利用者の環境にある実行ファイルを
外部プログラムとして呼ぶだけ。Scoop経由では `gs` のシムが作られ、
公式インストーラーでは `gswin64c` が入る。探索順は両方を拾う形にしてある。

## ライセンス

本体はMIT。直接の依存は次のとおりで、いずれも許諾ライセンス。

- `lopdf` 0.48.0 — MIT
- `subsetter` 0.2.6 — MIT OR Apache-2.0
- `image` 0.25.10 — MIT OR Apache-2.0
- `flate2` 1.2.0 — MIT OR Apache-2.0
- `jpeg-encoder` 0.7.1 — (MIT OR Apache-2.0) AND IJG
- `brotli` 9.1.6 — BSD-3-Clause AND MIT

推移的依存117件も確認し、GPL／AGPLを強制するものはなかった。
`r-efi` は MIT OR Apache-2.0 OR LGPL-2.1-or-later の三択で、MIT側を選べる。
Ghostscript（AGPLv3）は同梱せず、コードも使っていない。
グリフ名表はAdobe Glyph List（BSDライセンス）から生成した。

ソースは1ファイル550行以内に分割してある（`cargo fmt` 後）。
`cargo clippy --release --all-targets -- -D warnings` と `cargo test --release` を通る。
