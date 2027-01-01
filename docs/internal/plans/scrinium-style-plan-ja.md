# Scrinium Bib　出力スタイル管理の調査と実装計画案

対象は [v0.3.1](https://github.com/hkrkizum/scrinium-bib/tree/v0.3.1)。調査日 2026 年 12 月 21 日。競合各社の公開資料，CSL の定義，手元での整形試験を区別して記載する。各社のデスクトップ製品と Word アドインの実機比較は行っていない。

**文献例について**　この資料に掲載する著者・論文・掲載誌はすべて架空のものとする。DOI と PMID は表示確認用のダミー値を使う。今後の画面見本やテストデータにも架空の文献を用いる。

## 1　今回の到達点

**文献を選んで投稿先を切り替え，本文の引用と末尾の文献表を確認し，そのまま使える形で取り出せるようにする。** 日常は一覧から数操作で出力する。管理画面では書式を探し，手持ちの文献で比較し，お気に入りと既定を設定する。

書式には公開規格の [Citation Style Language（CSL）](https://citationstyles.org/) を使う。最初の提供範囲は，アプリ単独での管理・整形・静的出力と，個人用スタイルを複製して外部で編集する経路まで。次の段階で，よくある変更を画面から編集できるようにする。

| 操作 | 作るもの | 利用場面 |
| --- | --- | --- |
| 引用キーをコピー | `rowan2024`，`@rowan2024`，`[@rowan2024]` など | 既存機能。Quarto などで原稿側に整形を任せる |
| 本文引用をコピー | `(Rowan et al., 2024)`，`(1)`，`[1]` など | 選択した文献群を一つの引用箇所として整形する |
| 参考文献をコピー・保存 | 著者，題名，誌名，巻，頁などを投稿先に合わせた一覧 | メール，資料，投稿前の照合，文献表の貼り付け |
| スタイルを書き出す | `.csl` と必要な親ファイル・出典 | 別の端末に移す。後日同じ書式を再利用する |

**静的出力の制約**　番号や同年の a／b は今回選んだ集合の中で決まる。別の操作で一件ずつコピーすると，それぞれ 1 から始まる場合がある。既存原稿の番号を引き継いだり，貼り付けた文字列を後から自動更新したりしない。プレビューと出力メニューの両方にこの条件を示す。

## 2　競合の機能と取り入れ方

| 製品・画面 | 公開資料で確認できたこと | Scrinium Bib に取り入れる点 |
| --- | --- | --- |
| [EndNote 2025 for Windows](https://proquest.libguides.com/ld.php?content_id=80635986#page=456) の [Style Manager](https://rs.usaco.co.jp/product/endnote/tips/outputstyle/Output-Style-Open-Editor.html) | 名前入力で移動，分野で絞り込み，名前・分類順の並べ替え，お気に入りの一括操作。詳細情報と論文・書籍・章の出力例を切り替える。実文献のプレビューと複数件の書式付きコピーもある | 初期設定の場所と日常の選択メニューを分ける。未選択でも例を見られるようにする。お気に入り解除でファイルを削除しない |
| [EndNote のスタイル編集](https://rs.usaco.co.jp/product/endnote/tips/outputstyle/) | 本文引用，文献表，脚注，図表を分けて編集する。[文献タイプ別テンプレートと Generic](https://rs.usaco.co.jp/product/endnote/tips/outputstyle/setup3/Output-Style-Bibliography-Templates.html)，著者省略，曖昧さの解消，誌名辞書，並べ替え，値に連動する句読点を扱う。変更は別名で保存できる | 本文と文献表を別々に試す。配布版を保護し，個人版を作る。テンプレートが未定義のタイプも試験する |
| [Zotero の管理画面](https://www.zotero.org/support/styles)・[エディター](https://www.zotero.org/support/dev/citation_styles/reference_test_pane) | 公開リポジトリを名称，引用方式，分野で絞り，同じ書式をまとめられる。ローカルの CSL を追加・削除できる。選択中の実文献に対してコード，ページ指定，著者省略，再引用，言語の影響を確認できる | 投稿誌名で探せるようにし，共通の親を表示する。選択した同じ文献で二つの出力を比較する。個人版は[別のタイトルと ID](https://www.zotero.org/support/dev/citation_styles/style_editing_step-by-step)を持つ |
| [Zotero の出力](https://www.zotero.org/support/creating_bibliographies) | Quick Copy と，引用・文献表を指定してクリップボード，RTF，HTML，印刷へ出す経路がある。[誌名の自動略記と登録した略誌名](https://www.zotero.org/support/kb/journal_abbreviations)を区別する | 一覧からの即時コピーと，書式を確認してから出力する経路を両立する。登録済みの略誌名を優先する |
| [Mendeley Reference Manager](https://blog.mendeley.com/2024/03/05/whats-new-in-mendeley-our-most-recent-releases-2/)・[Mendeley Cite](https://www.mendeley.com/guides/mendeley-cite/05-choosing-and-changing-citation-styles) | 本体でコピー用の既定を選択。[本体 v2.141.0](https://www.mendeley.com/release-notes-reference-manager/v2.141.0) で独自 CSL のアップロード，[Cite v1.69.4](https://www.mendeley.com/release-notes-mendeley-cite/v1.69.4) でその読み込みと略誌名の拡充。Cite では書式の検索・切替，言語選択とプレビューができる | よく使う書式と既定をすぐ選べるようにする。将来の文書ごとの設定は別に持てるようにする |
| [Mendeley の CSL Editor](https://csl.mendeley.com/about/) | 雑誌名や書式名に加え，出力見本から近いスタイルを探し，ビジュアルエディターで調整できる | まずは出力比較で候補を選べるようにする。見本検索は高度な編集機能とともに後続に回す |

EndNote では [ライブラリでの選択と Word 文書の選択](https://rs.usaco.co.jp/product/endnote/faq/101.html)が別に管理される。Scrinium Bib でも，スタイルの試用，ライブラリ既定の変更，将来の原稿への適用を別操作にする。

## 3　架空の論文を 6 書式で比較した結果

比較用に著者 10 人の架空の論文「Indexing field notes in a simulated lunar archive.」を作成した。筆頭著者は Mira Rowan，掲載誌は Journal of Fictional Archives（略誌名 J Fict Arch），発行日は 2024 年 4 月 15 日，第 8 巻，142–149 頁とした。CSL JSON には著者を掲載順で登録し，句読点の処理を調べるために表題末尾のピリオドを残した。

| CSL の候補 | 本文 | 文献表で確認した違い（citeproc-js） |
| --- | --- | --- |
| [NLM/Vancouver・引用順](https://github.com/citation-style-language/styles/blob/5719b8d1fc6028ed6e0fc667a2415928d58fd531/nlm-citation-sequence.csl) | `(1)` | 先頭 6 人＋et al.，略誌名，142–9，DOI と PMID |
| [APA 第 7 版](https://github.com/citation-style-language/styles/blob/5719b8d1fc6028ed6e0fc667a2415928d58fd531/apa.csl) | `(Rowan et al., 2024)` | 10 人全員，正式誌名と巻を斜体，DOI を URL で表示 |
| [AMA 第 11 版](https://github.com/citation-style-language/styles/blob/5719b8d1fc6028ed6e0fc667a2415928d58fd531/american-medical-association.csl) | 上付き 1 | 先頭 3 人＋et al.，略誌名を斜体，DOI を表示 |
| [Nature](https://github.com/citation-style-language/styles/blob/5719b8d1fc6028ed6e0fc667a2415928d58fd531/nature.csl) | 上付き 1 | 先頭 1 人＋et al.，略誌名を斜体，巻を太字 |
| [SIST02（日本語）](https://github.com/citation-style-language/styles/blob/5719b8d1fc6028ed6e0fc667a2415928d58fd531/sist02.csl) | `(1)` | 10 人全員，正式誌名，日本語の巻・ページ表記 |
| [Elsevier（numeric, with titles）](https://github.com/citation-style-language/styles/blob/5719b8d1fc6028ed6e0fc667a2415928d58fd531/elsevier-with-titles.csl) | `[1]` | 10 人全員，略誌名，巻の後に年，DOI を URL で表示 |

この 6 系統を初版の**検証対象候補**とする。全誌の最新投稿規定への準拠を意味しない。比較には [CSL スタイル集の固定版](https://github.com/citation-style-language/styles/tree/5719b8d1fc6028ed6e0fc667a2415928d58fd531)，[citeproc-js](https://citeproc-js.readthedocs.io/en/latest/running.html)（npm citeproc 2.5.0）と [Pandoc](https://pandoc.org/MANUAL.html#citation-rendering) 3.1.11.1 の `--citeproc` を使った。両方ともローカルで処理した。6 系統とも書式を定義した独立スタイルを直接指定した。Scrinium Bib や競合製品本体での出力ではない。

### 出力スタイルの比較と実装計画

旧 HTML 版で左右に並べていた 6 書式の表示例を，書式別にまとめた。英文論文は上記の架空の 1 件。和文の合成文献は A と B を同時に引用し，C を引用した後に A を再引用した。句読点の重なりを含めて整形結果を残す。

書式とロケールの出典は [Citation Style Language](https://citationstyles.org/)（[CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)）。

#### NLM / Vancouver　引用順

| 英文 | A＋B | C | A 再引用 |
| --- | --- | --- | --- |
| (1) | (1,2) | (3) | (1) |

英文の文献表

1. Rowan M, Finch O, Marlow I, Vale T, Linden A, Wren J, et al. Indexing field notes in a simulated lunar archive. J Fict Arch. 2024 Apr 15;8:142–9. doi:10.0000/example.2024.001 PubMed PMID: 00000000.

和文の文献表

1. 山田太郎. うつ症状の回答パターンと尺度得点. 試験用雑誌. 2024.
2. 山田太郎. PHQ-9 と HAM-D の一致度と κ. 試験用雑誌. 2024.
3. 試験用研究班. 試験用の評価方法報告書. 2025.

#### APA　第 7 版

| 英文 | A＋B | C | A 再引用 |
| --- | --- | --- | --- |
| (Rowan et al., 2024) | (山田, 2024b, 2024a) | (試験用研究班, 2025) | (山田, 2024b) |

英文の文献表

Rowan, M., Finch, O., Marlow, I., Vale, T., Linden, A., Wren, J., Hale, C., Aster, E., Reed, N., & Bell, F. (2024). Indexing field notes in a simulated lunar archive. *Journal of Fictional Archives*, *8*, 142–149. https://doi.org/10.0000/example.2024.001

和文の文献表

- 山田太郎. (2024a). PHQ-9 と HAM-D の一致度と κ. *試験用雑誌*.
- 山田太郎. (2024b). うつ症状の回答パターンと尺度得点. *試験用雑誌*.
- 試験用研究班. (2025). *試験用の評価方法報告書*.

#### AMA　第 11 版

| 英文 | A＋B | C | A 再引用 |
| --- | --- | --- | --- |
| <sup>1</sup> | <sup>1,2</sup> | <sup>3</sup> | <sup>1</sup> |

英文の文献表

1. Rowan M, Finch O, Marlow I, et al. Indexing field notes in a simulated lunar archive. *J Fict Arch*. 2024;8:142-149. doi:10.0000/example.2024.001

和文の文献表

1. 山田太郎. うつ症状の回答パターンと尺度得点. 試験用雑誌. Published online 2024.
2. 山田太郎. PHQ-9 と HAM-D の一致度と κ. 試験用雑誌. Published online 2024.
3. 試験用研究班. 試験用の評価方法報告書. 2025.

#### Nature

| 英文 | A＋B | C | A 再引用 |
| --- | --- | --- | --- |
| <sup>1</sup> | <sup>1,2</sup> | <sup>3</sup> | <sup>1</sup> |

英文の文献表

1. Rowan, M. *et al.* Indexing field notes in a simulated lunar archive. *J Fict Arch* **8**, 142–149 (2024).

和文の文献表

1. 山田太郎. うつ症状の回答パターンと尺度得点. 試験用雑誌 (2024).
2. 山田太郎. PHQ-9 と HAM-D の一致度と κ. 試験用雑誌 (2024).
3. 試験用研究班. 試験用の評価方法報告書. (2025).

#### SIST02　日本語

| 英文 | A＋B | C | A 再引用 |
| --- | --- | --- | --- |
| (1) | (1, 2) | (3) | (1) |

英文の文献表

(1) Rowan, Mira, Finch, Owen, Marlow, Iris, Vale, Theo, Linden, Ada, Wren, Jules, Hale, Clara, Aster, Evan, Reed, Nina, Bell, Felix. Indexing field notes in a simulated lunar archive. Journal of Fictional Archives. 2024, 巻 8, ページ. 142–149.

和文の文献表

- (1) 山田太郎. うつ症状の回答パターンと尺度得点. 試験用雑誌. 2024.
- (2) 山田太郎. PHQ-9 と HAM-D の一致度と κ. 試験用雑誌. 2024.
- (3) 試験用研究班. 試験用の評価方法報告書. 2025.

#### Elsevier　番号順・論文名あり

| 英文 | A＋B | C | A 再引用 |
| --- | --- | --- | --- |
| [1] | [1,2] | [3] | [1] |

英文の文献表

[1] M. Rowan, O. Finch, I. Marlow, T. Vale, A. Linden, J. Wren, C. Hale, E. Aster, N. Reed, F. Bell, Indexing field notes in a simulated lunar archive., J Fict Arch 8 (2024) 142–149. https://doi.org/10.0000/example.2024.001.

和文の文献表

- [1] 山田太郎, うつ症状の回答パターンと尺度得点, 試験用雑誌 (2024).
- [2] 山田太郎, PHQ-9 と HAM-D の一致度と κ, 試験用雑誌 (2024).
- [3] 試験用研究班, 試験用の評価方法報告書, 2025.

### 試験で判明した注意点

- **親が必要な書式がある。** たとえば [Vancouver - NLM](https://github.com/citation-style-language/styles/blob/5719b8d1fc6028ed6e0fc667a2415928d58fd531/dependent/vancouver-nlm.csl) は，本文と文献表の整形規則を親の `nlm-citation-sequence` に委ねている。親がなければ必要な名前と ID を示す。参考文献の ISSN は掲載誌の検索に使い，原稿の投稿先を自動で決める根拠にはしない。
- **同じ CSL でも出力差がある。** NLM/Vancouver の 7 人以上の省略指定は 6 人，AMA は 3 人。今回の citeproc-js は指定どおりで，Pandoc 3.1.11.1 では両方とも 10 人全員が出た。SIST02 の巻・頁の表記にも差があった。比較用のエンジン一つを正解とはみなさず，スタイル定義と投稿規定に照らして期待値を決める。
- **句読点が重なる。** Elsevier の書式で両処理系ともに `archive., J Fict Arch` となった。入力から末尾のピリオドを外すと Pandoc では重複が解消した。原題を保存したまま整形時の警告と確認用の修正候補を出す。略語，疑問符，和文句点を一括削除しない。
- **キー末尾と年の枝番は独立する。** 既存の[合成文献 A・B・C](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/tests/fixtures/references.json)で APA を試すと，`study2024a` は 2024b，`study2024b` は 2024a になった。表題順などで決まる文献表と本文をまとめて整形し，保存済みキーを変更しない。

## 4　初版の操作と画面

**文献一覧**　既存の「引用キーをコピー」の近くに「引用・文献表」を置く。メニューに「本文引用をコピー」「参考文献をコピー」「確認して出力」「スタイルを管理」を並べ，既定の書式名を表示する。選択中の文献については右側の詳細パネルからも呼び出せる。常時表示するパネルは増やさない。

**管理画面**　幅を調整できる別ウィンドウを一つ開く。左の一覧で候補を選び，右に結果と情報を出す。幅が狭い場合は比較を縦に並べる。

| 画面内の場所 | できること |
| --- | --- |
| 上部 | スタイル名，雑誌名，略称，ISSN で検索。著者年・番号順・分野・言語・導入状態で絞る。値のない項目は不明とする |
| 左の一覧 | お気に入り，最近使ったもの，組み込み，追加したものを切り替える。現在の既定に印を付ける。タイトル，方式，親，更新情報，検証状態を表示する |
| 右の確認欄 | 選択した文献を使って本文引用・参考文献・不足項目を表示する。候補を一つ固定し，別の書式との違いを比較する。文献未選択ならサンプルと明記して論文，書籍，章，和文，団体著者を切り替える |
| 下部 | 「今回だけ使用」「ライブラリの既定に設定」「コピー」「ファイルに保存」を明確に分ける。追加・更新・複製・書き出し・削除は管理メニューにまとめる |

**例**　論文 3 件を選択 → 「確認して出力」 → NLM/Vancouver と AMA の本文と文献表を比較 → 略誌名がない 1 件を修正 → 再プレビュー → AMA で文献表を HTML に保存。この一連の操作で引用キー，検索条件，行選択，普段の既定スタイルを変えない。

### 初回の対応範囲

1. **探す・導入する。** 検証対象 6 系統と必要な親・言語ファイルを同梱する。初版のアプリ内検索は導入済みの範囲。未導入の投稿誌は [Zotero Style Repository](https://www.zotero.org/styles) へのリンクとローカル `.csl` の複数追加で補う。外部検索は明示操作とし，選択中の書誌を送信しない。
2. **更新・整理する。** 同じ ID と同じ内容は再登録しない。同じ ID で内容が変わる場合は新旧の比較，影響する子スタイル，更新取消，旧版への復帰を用意する。組み込み版は保護する。必要な親や既定を消そうとした場合は利用先と変更方法を示す。個人用に複製するときは新しい ID と題名を付ける。子の複製は親の実体と有効な言語を反映した独立版にする。
3. **外部編集を往復する。** 個人版を通常の CSL ファイルに書き出し，任意のエディターで変更して再読込できる。保存前に検証と試し刷りを行う。マクロや不明な設定を黙って捨てない。失敗時は元の版を維持する。
4. **整形する。** 選択順を初期値にし，出力画面内で並べ替えられるようにする。本文では複数件を一括引用し，必要に応じて文献ごとに引用ページを指定できるようにする。番号付け，連番の圧縮，著者年の区別，本文内と文献表内の並び順は CSL に従う。文献表は同一 ID を一度だけ載せる。原著の掲載ページと今回引用する頁を区別する。
5. **出力する。** プレーンテキストのコピーと UTF-8 の TXT／HTML 保存を必須にする。HTML は斜体，太字，上付き，リンク，ぶら下げを保つ。Windows で書式付きコピーが安全に実現できるか初めに試す。成立すれば標準テキストも同時に渡す。未対応環境では HTML 保存へ案内し，書式なしでは上付き番号などの意味が失われる場合に警告する。
6. **間違いを見つける。** 未入力の著者や年，未対応のタイプ，略誌名の欠落・複数候補，句読点の衝突を文献ごとに示す。対象行から書誌編集へ戻れるようにする。著者不明や年不明を許容するスタイルもあるため，不足候補と出力不能を区別する。解析エラー，未解決の親，読込不能，本文・文献表の対応崩れでは失敗を明示し，別の書式に自動変更しない。

## 5　実装の境界とデータ保護

[現行の要求仕様 QRT-01～04 と CSL-01～02](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/docs/rust_reference_manager_requirements_ja.md) から，P6 の整形検証を前倒しする。P4 の書誌ファイル出力とも共有できるようにする。既存の引用キーコピーと Word／CWYW の方針を維持する。

| 領域 | 方針 |
| --- | --- |
| 書誌の取り出し | [順序付きの複数選択](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/tools/gpui-probe/src/bin/library/table.rs#L35)を使い，選択した ID の完全な文献を一貫した読み取りでまとめて取得する。先頭著者しかない一覧表示用の行から文献表を作らない。DB 読取を終えてから整形する |
| 公開項目 | [文献モデル](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/crates/reference-domain/src/lib.rs#L35)から整形用のデータを作る。著者順，個人名と団体名，編者・訳者，日付の精度，誌名，巻号，頁，記事番号，DOI，PMID，URL を区別する。私的メモ，タグ，添付パス，連絡先，取込原文は整形処理や HTML に渡さない |
| タイプの対応 | [標準 71 種](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/crates/reference-domain/src/types.tsv)の全件に「直接対応・近似・未対応」を割り当てる。会議論文は `conference-paper` → `paper-conference`，Web は `web-page` → `webpage`。まず雑誌論文，書籍，章，会議論文，学位論文，報告書，Web，プレプリントの 8 系統で出力を検査する。近似は変換先を表示し，原データを更新しない |
| 誌名と日付 | [NBIB](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/crates/reference-import/src/nbib.rs#L19) の JT と TA を正式・短縮形として渡す。略称がなければ正式名で代用して知らせる。DP と DEP を混同しない。印刷版の年がある場合はそれを優先し，電子版だけなら電子公開日を候補にする。受理日を発行日へ流用しない |
| 設定・持ち運び | [現行の TOML 構成](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/docs/settings-ja.md) に合わせ，ライブラリの既定 ID・採用版・言語を `library.toml` に追加する。お気に入りは端末設定，履歴は端末の状態ファイルに保存する。個人用 CSL は設定フォルダー下で管理し，親・言語・出典を含めて書き出せるようにする。現行バックアップは端末のファイルを含めないため，移動・復元後に不足していれば明示して再導入を案内する |
| 既存操作 | [Ctrl+C と Ctrl+Shift+C](https://github.com/hkrkizum/scrinium-bib/blob/v0.3.1/tools/gpui-probe/src/bin/library/table.rs#L325)，`copy_format`，永続的な引用キーを維持する。スタイル変更によるキー書換えや全件の再索引を行わない |

### 技術の採否を先に判定する

- **整形処理**　独立した `reference-citation` を候補にし，画面・SQLite から隔離する。[Citationberg 0.7.0](https://docs.rs/citationberg/0.7.0/citationberg/) で解析し，[Hayagriva 0.10.1](https://docs.rs/hayagriva/0.10.1/hayagriva/) を Rust の第一候補にする。引用箇所の順に一つの処理単位へ渡し，最終的な本文と文献表を一緒に受け取る。番号欄，本文，装飾を区別した結果から画面・テキスト・HTML を作る。
- **変換リスク**　Hayagriva の [CSL JSON 経路](https://docs.rs/hayagriva/0.10.1/src/hayagriva/csl/taxonomy.rs.html#724-760) には短縮形の扱いと期間の日付に制約がある。[標準の書誌モデル](https://docs.rs/hayagriva/0.10.1/src/hayagriva/csl/taxonomy.rs.html#285-294)で長短誌名を持たせる方式も比較する。日付範囲を無検査で渡さない。採否は試験後に決める。citeproc-js と Pandoc は比較用で，アプリへの同梱を前提にしない。
- **ファイルと配布**　[CSL 1.0.2](https://docs.citationstyles.org/en/stable/specification.html) を基準に独立・従属・言語ファイルを区別する。親とその版はローカルで解決する。XML 外部実体，外部参照の自動取得，過大サイズ，過深な入れ子，循環参照を拒否する。HTML はエスケープし，リンク先は安全なスキームに限る。[スタイル](https://github.com/citation-style-language/styles#licensing)と[ロケール](https://github.com/citation-style-language/locales#licensing)の CC BY-SA 3.0 表示，CSL へのリンク，著者・貢献者・翻訳者の保持，改変時の表示と継承を配布物で検査する。
- **性能**　起動時に全スタイルと全書誌を展開しない。書式の索引には名前，識別子，親，分野などだけを置く。整形は画面外で実行し，選択やライブラリが途中で変わった結果を破棄する。プレビューを一部に制限する場合も，採番と年の枝番は全選択を対象に確定してから表示する。閉じた後のキャッシュには上限を設ける。

## 6　開発順と合格条件

機能ごとに期待値を固定し，失敗するテスト，実装，整理の順に進める。各段階で開発ブランチにコミットし，CI で確認する。以下は計画のみで，Rust 実装の試験結果ではない。

| 順 | 区切り | 合格の目安 |
| --- | --- | --- |
| 01 | 整形エンジン・クリップボードの小試験 | 6 系統の本文と文献表を同一入力で比較する。最低限，番号順と著者年で，再引用，並べ替え後の再採番，同年の区別，多著者省略，略誌名，和文，団体名に合格する。相違があればスタイル別に未対応点を残し，無断で一致扱いにしない。Windows 上で斜体・上付き・日本語を貼り付けてみる |
| 02 | 選択文献の取得と書誌変換 | 71 種の対応表に漏れがない。8 系統と架空の NBIB に含めた複数の著者を照合する。個人用メモ等に埋めた検査文字列が出力に含まれない。原本とキーが変わらない |
| 03 | スタイルの追加・管理・永続化 | オフラインで同梱版を使える。親不足・同一 ID の重複・更新取消・個人版の複製・再起動・ライブラリ切替・以前の設定からの移行を検証する。外部 CSL の読込失敗時も既定を保つ |
| 04 | 一覧から比較・出力 | 検索，お気に入り，既定の選択，試用と取消，複数文献の選択順，コピー，HTML／TXT 保存を通しで検証する。プレビューと出力の著者・番号・順序が一致し，元のキーボード操作が変わらない |
| 05 | 回帰・配布 | A＋B，C，A の 3 箇所・延べ 4 引用で文献表 3 件。番号順で B を除くと C が 2 になり A は 1 のまま。10 万件のライブラリで 1・10・100・1,000 件を選び初回／再表示時間と開閉後のメモリを v0.3.1 と比較する。待機中の再描画と継続的なメモリ増加を検査する。Windows・Linux の配布物でネットワークなしの初回起動と帰属表示を確認する |

実装時は `mise run QA-full` と `mise run library:check` を通す。同梱可能とするスタイルは処理系の版と試験の合否を明記し，検証していない外部 CSL はプレビュー可能でも同じ保証を付けない。

## 7　その次に実装するもの

### 第 2 段階と第 3 段階

[出力スタイルの検索と編集の手引き](../../style-editing-ja.md)に，実装した操作と対応範囲をまとめた。以下に当初の計画を残す。

**第 2 段階　設定画面からの編集。** まず対応済みのテンプレートを複製し，本文と文献表の別に，括弧・区切り・上付き，著者の省略条件と表示人数，誌名の正式・略称，DOI／URL，頁範囲を編集する。変更前後を比較して保存し，取り消せるようにする。任意の外部 CSL のマクロを安全に変換できない項目は読取専用にし，別の項目を壊さない。

**第 3 段階　雑誌と文献タイプの拡充。** 誌名辞書と複数略称，アプリ内での公開カタログ横断検索と選択更新，投稿規定の見本からの候補検索，文献タイプ別のフィールド配置，値が欠けた場合の条件付き句読点，整形見本を使った高度なエディターを順に評価する。RTF・印刷，コレクションや保存済み検索からの一括出力もここで再評価する。

**別に扱う機能。** EndNote 独自の `.ens` 読み書き・変換，Word 標準フィールド，CWYW，文書全体の自動採番，脚注と再引用規則，図表，BibTeX／BibLaTeX／CSL JSON のファイル連携は初版の対象外とする。CSL の表示言語の切替と，和文・英文の各文献に異なる規則を自動適用する[多言語拡張](https://citeproc-js.readthedocs.io/en/latest/csl-m/index.html#cs-layout-extension)も分けて扱う。

初版の優先順位は，**手持ちの投稿誌スタイルで正しく出すこと，日常の切替を速くすること，自分で直せる範囲を広げること**の順とする。独自の `.ens` が必須の場合は，該当スタイルの出力見本と投稿規定を最初の試験資料に加え，CSL での再現範囲を先に判断する。
