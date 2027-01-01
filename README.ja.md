# gyuttopdf

PDF のファイルサイズを小さくする CLI です（バージョン 0.12.0、`dev` ブランチ。`main` は 0.6.0 のままです）。Rust 製の単一バイナリーで、実行環境の追加インストールは要りません。

[English](README.md)

Zenn の記事「[【PDF圧縮】約40年続く業界標準Ghostscriptを、Rust 自前実装で抜いた話](https://zenn.dev/ikora/articles/b50ca6275eddc9)」で紹介されていた手法を、CLI として実装した場合にどこまで小さくできるか試すために作りました。記事の Karui 本体は OSS ではないため、コードは参照せず、手法だけを参考にしています。依存ライブラリーはいずれもパーミッシブライセンスです。

Ghostscript はページを解釈して文書を作り直します。gyuttopdf は元のオブジェクトを保ったまま縮小するため、構造ツリー、注釈、フォームは残ります。等価に変換できない要素は変換せず、理由を注記に出します。構造ツリーや注釈を残したままファイルサイズを小さくしたい場合に使えます。再蒸留が必要な場合は `--via-gs` で、インストール済みの Ghostscript に処理を渡せます。`--chain gs,strong` のように、Ghostscript と gyuttopdf を続けて適用することもできます。

## 実測

実際にどの程度小さくなるかは、ファイルの作り方によって大きく変わります。バージョン 0.6.0 で 2026-12-27 に、手元の PDF 5 件、arXiv の Attention 論文、実証用サンプルで測定しました。Ghostscript `/ebook` との比較には Ghostscript 10.08.1 を使いました。表の単位はバイトです。処理時間は測定していません。

| PDF | 元 | standard | strong | redistill | gs /ebook |
|---|---:|---:|---:|---:|---:|
| 業務文書 A（9 ページ） | 444,678 | 270,918 | 183,043 | 183,043 | 273,878 |
| 業務文書 B（30 ページ） | 901,126 | 607,307 | 395,218 | 395,187 | 586,592 |
| 講義資料（18 ページ） | 1,256,699 | 235,868 | 117,563 | 117,563 | 193,380 |
| 取扱説明書（67 ページ） | 1,852,237 | 1,288,418 | 1,100,150 | 1,100,150 | 1,283,313 |
| 規格書（434 ページ） | 3,316,157 | 2,958,708 | 2,642,086 | 2,641,414 | 2,846,950 |
| arXiv Attention（15 ページ） | 2,215,244 | 335,345 | 275,681 | 274,542 | 215,279 |
| CFF 丸ごと埋め込み（1 ページ） | 5,216,061 | 7,132 | 7,132 | 7,132 | 346,273 |

strong では、手元の PDF 5 件がいずれも Ghostscript `/ebook` より小さい結果になりました。ただし条件はそろっておらず、strong は構造ツリーとヒンティングを除去し、Ghostscript も構造ツリーを引き継ぎません。

arXiv 論文では、strong が 275,681 バイト、Ghostscript `/ebook` が 215,279 バイトでした。LaTeX で作られた PDF には Type1 フォントと細かい Form XObject が多く、ページを作り直す Ghostscript のほうが小さくできます。画像品質の設定の違いも差の一部です。

CFF のサンプルでは、20 文字のために原ノ味明朝全体を埋め込んだ 5.2 MB のファイルが、サブセット化により 7,132 バイトになりました。

その他のプリセットの結果は次の表のとおりです。

| PDF | print | web | archive |
|---|---:|---:|---:|
| 業務文書 A | 285,192 | 274,059 | 271,895 |
| 業務文書 B | 901,126 | 541,825 | 799,781 |
| 講義資料 | 236,376 | 283,158 | 236,804 |
| 取扱説明書 | 1,335,183 | 1,316,536 | 1,290,002 |
| 規格書 | 3,316,157 | 3,195,730 | 3,006,194 |
| arXiv Attention | 517,267 | 310,544 | 400,044 |

print では 2 件の出力が入力より大きくなったため、入力ファイルを変更せずに出力しました。CMYK への変換と 300 dpi の維持により、サイズが増える場合があります。

すべての出力が `qpdf --check` を通過しました。`pdftotext` で抽出したテキストは、空白を除いて元のファイルと一致しました。レンダリング結果も、画像の再エンコードによる差を除いて一致しています。

## 使い方

入力ファイルを指定して実行してください。出力ファイル名を省略した場合は、入力ファイル名に `.gyutto` を付けた名前で出力します。

```
gyuttopdf 入力.pdf                 # 入力.gyutto.pdf を出力します
gyuttopdf --preset strong 入力.pdf -o 出力.pdf
gyuttopdf --quality 80 --dpi 150 入力.pdf
gyuttopdf --gray 入力.pdf
gyuttopdf --via-gs 入力.pdf        # Ghostscript で再蒸留
gyuttopdf --analyze 入力.pdf       # 圧縮せず容量内訳と推奨手段を診断
gyuttopdf --best 入力.pdf          # 解析＋並列試行で最小サイズを自動採用
gyuttopdf --chain gs,strong 入力.pdf
gyuttopdf --version
gyuttopdf --help
```

変換結果が入力より大きくなる場合は、入力ファイルを変更せずに出力します。`--allow-larger` を指定すると、変換結果を出力します。ユーザーパスワードが空の暗号化 PDF は、警告を出して復号し、処理します。パスワードが必要なファイルでは `--password` を指定してください。出力は暗号化されず、権限制限も外れます。署名付き PDF は処理によって署名が無効になるため、既定では処理せず、エラーで終了します。`--force` を指定した場合に限り処理します。

プリセットは用途に合わせて選んでください。個別オプションを指定した場合は、個別オプションが優先します。

| プリセット | 内容 |
|---|---|
| `standard` | 既定。品質 80、150 dpi。構造・ヒンティング・色・注釈は保つ |
| `strong` | 品質 65、110 dpi。構造ツリーとヒンティングも除去する |
| `redistill` | strong、注釈の焼き込み、JavaScript と添付ファイルの除去、透明度グループの平坦化 |
| `print` | 品質 92、300 dpi。CMYK 化、サンプリング 444 |
| `web` | 品質 75、120 dpi。線形化し、JavaScript と添付ファイルを除去する |
| `archive` | 品質 90、300 dpi。PDF/A-2b 寄りに整形し、メタデータを保つ |

### オプション

- `--quality N` / `--dpi N`: JPEG 品質と画像の目標解像度（dpi は 0 で縮小なし）
- `--sampling 444|422|420`: JPEG の色差サンプリング（既定 420、print と archive は 444）
- `--no-fonts` / `--no-images` / `--no-content`: 各処理を止める
- `--subset-form-fonts`: 記入フォームで使うフォントもサブセット化する（既定では丸ごと残し、後から入力した文字のグリフが不足しないようにします）
- `--keep-metadata`: `/Metadata` を残す
- `--strip-structure` / `--keep-structure`: 構造ツリーを除去する／保つ
- `--strip-hinting` / `--keep-hinting`: TrueType のヒンティングを除去する／保つ
- `--gray` / `--rgb` / `--cmyk` / `--mono`: 色変換（画像と描画色。パターンも変換します。`--mono` は 1 bit の白黒 2 値化）
- `--mono-threshold V`: `--mono` の輝度の閾値。0.0 から 1.0（既定 0.5）
- `--mono-dither`: `--mono` の画像変換に Floyd-Steinberg ディザを使う（既定では無効）
- `--strip-annotations`: 注釈とフォームを除去する
- `--strip-javascript`: JavaScript と危険なアクションを除去する（リンクは残る）
- `--strip-attachments`: 添付ファイルを除去する
- `--flatten`: フォームと注釈の外観をページへ焼き込む
- `--linearize` / `--no-linearize`: 線形化する／しない
- `--pdfa`: PDF/A-2b 寄りに整形する（適合は保証しない）
- `--subset pdfa-2b|pdfx-4|pdfua-1`: サブセット向けに整形する（適合は保証しない）
- `--compat 1.4|1.5|1.6|1.7|2.0`: 出力する PDF 版（1.4 ではオブジェクトストリームなし）
- `--target any|acrobat|sumatra|pdfjs|pdfium`: 対象ビューアー
- `--brotli` / `--no-brotli`: BrotliDecode で圧縮する／しない（PDF 2.0 拡張。読めるビューアーが限られる）
- `--zopfli` / `--no-zopfli`: Flate ストリームを zopfli で圧縮する／しない（大幅に遅いが少し小さくなる。1文書あたり120秒の上限があり、超えた分のストリームは通常の Flate で圧縮して件数を報告する）
- `--inline-forms` / `--no-inline-forms`: 1 回だけ使われる Form XObject を展開する／しない（既定で展開）
- `--aggressive`: 透明度グループも平坦化する（半透明の重なり合成が変わる場合がある）
- `--via-gs`: インストール済み Ghostscript で再蒸留する（構造や注釈は失われる）
- `--analyze`: 圧縮せずにストリーム内訳・実効 DPI・制約・推奨手段を表示する
- `--json`: `--analyze` の結果を JSON で表示する（`--analyze` と併用）
  キーには `schema_version`、`tool_version`、`encrypted`、Ghostscript の有無、
  `resource_pruning` の対象と見送り理由、出力の自己検証に使う
  `verification_baseline`、`constraint_codes` が含まれます。キーとコードは
  表示言語で変わりません。
- `--best` / `--best=all`: 解析で候補を絞って（`--best=all` は `standard`、`strong`、`--via-gs`、`--chain gs,strong`、`--chain strong,gs` の 5 候補すべて）並列試行し、最小の結果を採用する（`--gray` 等の色変換も引き継ぐ）
- `--chain C`: `gs,strong` や `strong,gs` のように多段組み合わせ圧縮を実行する（段は `standard|strong|redistill|gs` から 2～4 段）
- `--gs-path PATH`: Ghostscript の実行ファイル（既定は環境変数 `GYUTTOPDF_GS`、次に PATH 上の `gs`、Windows では `gswin64c`、`gswin32c` の順）
- `--strict`: 警告になる変換がある場合はエラーで止める
- `--password PW`: 暗号化 PDF のパスワード（出力は復号され、暗号化と権限制限は外れます）
- `--password-env NAME`: パスワードをコマンドラインではなく環境変数 `NAME` から読みます
- `--allow-larger`: 出力が入力より大きい場合でも変換結果を書く
- `--force`: 署名付き PDF でも処理する（署名は無効になる）
- `--lang CODE`: メッセージの言語 `en` または `ja`（既定は環境変数 `GYUTTOPDF_LANG`、次に英語。システムのロケールは使いません）

オプションの組み合わせは処理前に検証します。次の組み合わせを指定した場合、gyuttopdf は出力ファイルを書き出さず、エラーで終了します。

- 色変換オプションの複数指定
- 対になるフラグの同時指定
- `--flatten` と `--strip-annotations` の同時指定
- `pdfua-1` と構造ツリー除去の組み合わせ
- `pdfa-2b`、`pdfx-4`、`pdfua-1` と合わない `--compat`
- サブセット指定と `--brotli` の組み合わせ
- BrotliDecode を読めない対象ビューアーへの `--brotli` の指定
- `--aggressive` と `--no-inline-forms` の同時指定
- `--via-gs` と `--pdfa`、`--subset`、注釈・JavaScript オプションの組み合わせ

情報が失われる変換では警告を表示します。構造ツリーの除去、色変換、注釈・JavaScript・添付の除去、フォームの焼き込み、サブセット適合宣言の除去、BrotliDecode 入力の Flate への変換、暗号化と権限制限を外す復号、縮小できなかった場合に入力ファイルを変更せずに出力することが対象です。`--strict` を指定すると、これらの変換はエラーになり、処理を終了します。

## 削減の仕組み

フォントのサブセット化が中心です。Type0 / CIDFontType2 / Identity-H・V の埋め込み TrueType では、ページ、Form XObject、注釈の外観、Type3 CharProcs の描画コマンドから使用中の CID を集め、使われていないグリフを `subsetter`（typst、MIT OR Apache-2.0）で除去します。ページ側の CID は変更せず、`/CIDToGIDMap` を作り直します。

単純フォントは PDF 仕様の simple font で、1 バイトコードで文字を指定するフォントです。Office 系の PDF では CID フォントと単純フォントが同じ FontFile2 を共有している場合があるため、単純フォントを先に Type0 へ変換します。変換しないと、共有されているフォントファイルをサブセット化できません。同じフォントのサブセットが複数ある場合は、グリフの和集合を持つ 1 つのフォントに統合します。Microsoft Print to PDF では DescendantFonts と FontDescriptor が直接辞書として書かれており、間接オブジェクトへ昇格させるまではサブセット化が適用されませんでした。実例として、Microsoft Print to PDF で作られた 748,532 バイトの 2 ページのファイルでは、昇格前は strong でも 672,261 バイトでした。昇格後はフォント 4 件がサブセット化され、strong で 98,032 バイトになりました。

直接埋め込まれた CFF（CIDFontType0）では、使用中のグリフだけを残し、charset と FDSelect を作り直します。埋め込み Type1 フォントは、使用中のグリフだけを残して CFF（Type1C）へ変換します。eexec と CharStrings の復号、Type2 CharString への変換、CFF の構築は、いずれも自前で実装しています。記入可能な AcroForm フィールドで使うフォントは、既定ではサブセット化しません。後から入力した文字のグリフが不足しないようにするためです。`--subset-form-fonts` を指定すると、ASCII の範囲と既存の入力値だけを残してサブセット化します。

1 回だけ使われる Form XObject は、呼び出し側のコンテンツへ展開し、資源名を付け替えます。透明度グループでは、呼び出し側で設定されたアルファを、グループ内部の ExtGState へ掛け直す必要があります。isolated または knockout のグループ、レイヤー、パターン、ソフトマスク、注釈の外観、複数回使われる Form XObject は展開しません。`--aggressive` を指定すると透明度グループも展開しますが、半透明の要素が重なる部分の合成結果が変わる場合があります。

画像については、DCTDecode のストリームを取り出してから再エンコードします。PowerPoint で作られた PDF にある `[FlateDecode DCTDecode]` の二重のラップは、この処理で除去されます。表示サイズは CTM から求め、目標 DPI と合わせて縮小するかどうかを決めます。縮小は、表示サイズと目標 DPI から求めた倍率が 0.85 未満の場合に限ります。Flate で保持された生の画素は、標本調査で色数が標本数の 4 分の 1 を超える場合（上限 20,000 色）に写真と判定して JPEG へ変換します。色数の少ない図表は Flate のまま保持し、縮小できる場合に限り再エンコードします。ICCBased、Indexed、CMYK、CalGray、CalRGB にも対応しており、ICC プロファイルは除去して、sRGB を前提とした Device 系の色空間へ変換します。1、2、4、16 bit の画像も展開して処理します。SMask を持つ画像は、マスクも同じ倍率で縮小できる場合に限り縮小します。

描画コマンドも短縮します。DeviceRGB で R = G = B となる `sc` / `SC` は `g` / `G` へ置き換えます。`g` は色空間を変更するため、灰色以外の色が現れた時点で元の色空間の指定を再び出力します。軸に平行な矩形を描く `m l l l h` は `re` へ置き換え、実数は小数第 4 位まで丸めます。書き換えたストリームは読み戻して元の演算子列と比較し、一致しない場合は書き換えません。

その他の処理として、すべての辞書から `/Metadata` と `/PieceInfo` を除去し、ページから `/Thumb` を除去します。`--keep-metadata` を指定すると `/Metadata` を保持します。注釈、JavaScript、添付ファイルの除去と、フォームおよび注釈の外観をページへ焼き込む処理にも対応しています。リンクの `/GoTo` と `/URI` は保持します。色変換はグレー、RGB、CMYK の間で行い、ICC プロファイルを用いない単純な変換式を使います。パターンも色変換します。PDF/A に寄せた整形では、出力インテントと XMP の pdfaid を追加し、JavaScript と添付ファイルを除去して、埋め込まれていないフォントを一覧表示します。出力インテントに含める sRGB の ICC プロファイルは自前で生成しています。入力ファイルの PDF 版とサブセットへの適合の主張は検出して表示し、出力ファイルで宣言しない適合区分は XMP から除去します。BrotliDecode で圧縮された入力は Flate へ変換します。この変換では、ファイルサイズが増える場合でも変換結果を出力します。

ストリームは Flate の最高圧縮レベルで再圧縮し、`--zopfli` を指定した場合は zopfli で、`--brotli` を指定した場合は Brotli の品質 9 で圧縮します。内容が同一のオブジェクトは統合し、幅配列 `/W` と ToUnicode CMap は短い形式へ書き換えます。不要なオブジェクトは除去し、オブジェクトストリームと xref ストリームを用いて出力します。lopdf が無圧縮で出力する xref ストリームは、出力後に圧縮します。

次の 2 つの処理は、明示的に指定した場合にのみ実行します。`--strip-structure` は構造ツリーを除去するため、読み上げに使う情報が失われます。`--strip-hinting` は TrueType のヒンティングを除去します。事前の調査では、ヒンティング除去によりフォントファイルの合計が業務文書 A で 152,830 バイトから 81,792 バイト程度、講義資料で 75,288 バイトから 47,188 バイト程度まで減る見込みでした。実装では name テーブルを残すため、実際の削減量は事前調査の見込みより小さくなります。実装後のフォント合計は、個別には測定していません。ただし小さい文字の線が細くなる場合があり、Windows の Acrobat 等での見え方は確認できていません。

## 対応範囲と制限事項

署名付き PDF は `--force` を指定した場合に限り処理し、署名は無効になります。

JPEG 2000、JBIG2、CCITT の画像は変換せずに保持します。PDF の版を下げる変換でも保持し、その旨を警告に表示します。WebP、AVIF、JPEG XL は PDF の仕様に含まれていないため使用しません。グリフを特定できないコードを含むフォントは変換せず、共有する FontFile2 も変更しません。パターンの色変換は、タイリングパターンの内容流、下地色、シェーディングパターンを対象とします。

PDF/A、PDF/X、PDF/UA については、形式の整形と注記の表示までを行い、適合は保証しません。PDF/X と PDF/UA では色と構造の保持が中心であり、出力インテントやタグ付けの検証は行いません。

BrotliDecode は PDF 2.0 の拡張仕様です。Acrobat、PDF.js、PDFium の既定の設定では開けません。SumatraPDF、MuPDF を基盤とするビューアー、Ghostscript では読み込めます。

zopfli は使用していません。この文書の測定対象では効果を測定しておらず、処理時間との釣り合いで採用を見送っています。

辞書やフォントを最初から作り直す処理は行いません。文書の再構築が必要な場合は `--via-gs` を使用してください。Ghostscript 本体は同梱しておらず、そのコードも使用していません。利用者の環境にインストールされた実行ファイルを外部プログラムとして実行します。Scoop 経由でインストールした場合は `gs` というシムが作成され、公式インストーラーでは `gswin64c` がインストールされます。実行ファイルの探索は、両方の形式に対応しています。

## ライセンス

利用と再配布の条件は MIT ライセンスに従います。直接の依存関係は次のとおりで、いずれもパーミッシブライセンスです。

- `lopdf` 0.48.0（MIT）
- `subsetter` 0.2.6（MIT OR Apache-2.0）
- `image` 0.25.10（MIT OR Apache-2.0）
- `flate2` 1.2.0（MIT OR Apache-2.0）
- `jpeg-encoder` 0.7.1（(MIT OR Apache-2.0) AND IJG）
- `brotli` 9.1.6（BSD-3-Clause AND MIT）
- `serde` 1.0.230（MIT OR Apache-2.0）
- `serde_json` 1.0.158（MIT OR Apache-2.0）
- `zopfli` 0.8.4（Apache-2.0）

推移的依存についても確認し、GPL または AGPL の適用を強制するものはありませんでした。`r-efi` は MIT、Apache-2.0、LGPL-2.1-or-later のいずれかを選択でき、MIT を選択できます。Ghostscript（AGPLv3）は同梱しておらず、そのコードも使用していません。グリフ名の表は Adobe Glyph List（BSD ライセンス）から生成しました。

## 開発

ソースファイルは、`cargo fmt` の適用後に 1 ファイル 550 行以内となるよう分割しています。`cargo clippy --release --all-targets -- -D warnings` と `cargo test --release` はいずれも通過しています。貢献の方法は [CONTRIBUTING.md](CONTRIBUTING.md)、予定と既知の不足は [ROADMAP.md](ROADMAP.md) を参照してください。
