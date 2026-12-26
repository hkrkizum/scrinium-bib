# PDFium と Hayro の比較

Scrinium Bib v0.5.2 を基準に，PDF の処理を Rust の実行ファイルに組み込めるか調べた。**現時点では PDFium を継続する。** Hayro は配布と初期化で有利だが，今回の文字抽出では実際の論文で単語の境界が失われた。文献管理では，図と本文が読めることに加え，引用箇所の選択，コピー，検索を維持したい。

[計測コード](../../../tools/pdf-compare/) · [時間とメモリ](timing.csv) · [文字，座標と画像の比較](accuracy.csv) · [拡大表示の先行検証](../v0.4.x-pdf-review-ja.md)

## 配布サイズ

同じ Rust ワークスペースで個別にリンクし，release でシンボルを除いた。PDFium 版は 2,803,040 バイトに実行時に読み込む libpdfium.so の 8,283,704 バイトを足して 10.57 MiB。Hayro 版は 7,689,504 バイトで 7.33 MiB。差は 3.24 MiB（約 31%）だった。Hayro は標準の組み込みフォントと CMap を使い，PDF 用の外部ファイルを必要としなかった。Linux の libc などには依存する。

この差は比較用プログラムに限る。GUI 本体，既存依存とのコード共有，ライセンス，Windows 版のサイズは含まない。GUI を一つのファイルにするには，別配布の PDF ライブラリを不要にすることに加え，OS 側の描画環境やフォントの前提も明記する必要がある。

## 描画とメモリ

| 幅 | エンジン | 開く | 初回描画 | 開いて描画完了 | 再描画 | 文字と座標 | ピーク RSS |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,200 px | PDFium | 1.32 | 11.69 | 13.84 | 8.86 | 0.76 | 22.61 |
| 1,200 px | Hayro | 0.17 | 15.24 | 15.41 | 11.15 | 2.43 | 25.25 |
| 2,400 px | PDFium | 1.28 | 41.16 | 44.20 | 37.46 | 0.68 | 66.74 |
| 2,400 px | Hayro | 0.15 | 43.13 | 43.28 | 39.85 | 2.10 | 70.11 |

時間は ms，RSS は MiB。各資料の中央値を求め，その 8 件の中央値を示した。「開いて描画完了」は各試行で合計してから集計した。別プロセスの起動時間，GPU への転送，画面への表示，アプリのアイドル時のメモリは含まない。

- 1,200 px の英文論文では，開いて描画完了まで PDFium が 14.90 ms，Hayro が 21.74 ms。再描画は各 5.67 ms と 16.56 ms だった。
- 2,400 px のスキャン画像では，同じ初回の合計が各 70.77 ms と 60.76 ms，ピーク RSS は各 92.07 MiB と 69.56 MiB だった。資料によって優劣が変わる。
- 画質の比較には Poppler の出力を使った。3 枚のいずれかで RGB の最小成分が 245 未満の画素を集め，チャネル別の絶対差を平均した。2,400 px の和文では PDFium が 24.63，Hayro が 21.88，英文論文では各 46.29 と 59.54 だった。字形の位置が少しずれても値が変わるため，この値で鮮明さの順位は決められない。和文資料の太字や罫線の太さにも差があった。

## 文字と検索

PDFium はページのテキストと各文字のインク範囲を取得した。Hayro は描画時のグリフ列を別の Device でたどり，Unicode と輪郭の矩形を取り出した。Hayro 側には座標から空白や改行を推定する処理を加えていない。Type 3 フォントの矩形にも未対応。この試作結果は，Hayro で再構成できる精度の上限を示すものではない。

| 比較項目 | PDFium | Hayro |
| --- | ---: | ---: |
| 合成 5 ページで空白以外の文字が原稿と一致 | 5/5 | 5/5 |
| 空白と改行を 1 空白にそろえて原稿と一致 | 5/5 | 0/5 |
| 合成資料の空白以外の文字矩形 | 5,826 | 5,826 |
| 合成資料の検索 | 19/19 | 19/19 |
| 英文論文の検索 | 5/5 | 2/5 |
| 和文統計資料の検索 | 4/4 | 4/4 |

両方の幅で件数は同じ。大文字と小文字を区別せず，空白の連続を 1 空白にして部分一致を調べた。GUI の検索処理やマウス操作の試験は含まない。画像のみの 1 ページは両方で文字も矩形も 0 件だった。OCR は使っていない。

- 合成資料では Hayro の抽出結果が各ページ 1 行に連結された。1,200 px の 5 資料で対応する文字矩形の中心は PDFium と平均 0.31〜0.44 px ずれた。矩形の存在だけで選択範囲や読み順の正しさは判断できない。
- 英文論文では Hayro が空白も改行も返さず，`This Python module uses matplotlib` など 3 語句が見つからなかった。空白を除く文字列は Poppler と一致した。PDFium では行末のハイフン 4 個が制御文字になり，欄外の DOI の順も異なった。
- 和文統計資料では Poppler と PDFium の空白以外の文字数が 2,545，Hayro が 2,676。差の 131 個は同じ場所に同じ文字を重ねて描いたものだった。一方，英文の合字にも同じ矩形の文字があるため，一律に重複を除くと語が壊れる。

次の移行判定では，単語境界と段組みの復元，重ね描きと合字の区別を先に試す。さらに縦書き，回転，未埋め込みフォント，Type 3，ページの部分描画，選択操作，異常な入力への上限を同じアプリで比較する。現在の別プロセスによる障害の分離も維持する。

## 条件と再現手順

Linux x86_64，AMD EPYC 9V74，4 CPU 相当，rustc 1.100.1。PDFium 8179 と pdfium-render 0.9.8，Hayro 0.10.0。1 資料につき 2 幅，2 エンジン，6 回ずつ順序を交互にして直列に計 192 プロセスを実行した。各回ともファイル全体の読み込みと最初のページの取得を計測し，全面を 4 バイト毎画素で描画して所有バッファへコピーした。文字と座標の取得は初回描画直後に 1 回。続けて同じページをキャッシュを保ったまま 4 回描画した。保存時間は除外した。RSS は Linux の wait4 が報告する子プロセス全体の最大値。OS のファイルキャッシュは消去していない。現行アプリのズーム時のタイル描画とは負荷が異なる。

合成資料は 600 × 800 pt の英文，和文，数式，二段組，グラフ，スキャン画像。英文のみ 12 ページで，すべて先頭ページを評価した。公開資料は次の 2 件を利用し，PDF 本体や抽出本文は収録しない。期待値は合成資料では作成時の文字列，公開資料では pdftotext 25.03.0 の出力を参考とした。

- [Daniel Foreman-Mackey, corner.py, JOSS 1(2), 24](https://doi.org/10.21105/joss.00024)（[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)）
- [総務省統計局「人口推計 2025 年 1 月報」](https://www.stat.go.jp/data/jinsui/pdf/202501.pdf)（[利用条件](https://www.stat.go.jp/info/riyou.html)）

リポジトリのルートで実行する。生成と分析には ReportLab 4.4.9，Pillow 13.0.0，NumPy 2.3.5，DejaVu Serif 2.37，BIZ UDPGothic 1.051，pdftoppm 26.05.0 を使った。合成資料だけを再測定する場合は curl の 2 行と public_cases.py を省く。計測用の Rust ワークスペースは通常のビルドや配布には含めない。

```bash
t=tools/pdf-compare
d="$PWD/target/pdf-compare"
mkdir -p "$d/in"
export SCRINIUM_JA_FONT="$(fc-match -f '%{file}' 'BIZ UDPGothic')"
python3 "$t/fixtures.py" "$d/in"
curl -fsSL https://www.theoj.org/joss-papers/joss.00024/10.21105.joss.00024.pdf -o "$d/in/joss.pdf"
curl -fsSL https://www.stat.go.jp/data/jinsui/pdf/202501.pdf -o "$d/in/stat.pdf"
python3 "$t/public_cases.py" "$d/in"
python3 -m unittest discover -s "$t"
mise run setup:pdfium
cargo nextest run --release --locked --manifest-path "$t/Cargo.toml"
cargo build --release --locked --manifest-path "$t/Cargo.toml"
export SCRINIUM_TEST_PDFIUM="$PWD/tools/gpui-probe/target/debug/pdfium/libpdfium.so"
python3 "$t/measure.py" "$d/in" "$d/out" > "$d/timing.csv"
python3 "$t/analyze.py" "$d/in" "$d/out" 1200
python3 "$t/analyze.py" "$d/in" "$d/out" 2400
```
