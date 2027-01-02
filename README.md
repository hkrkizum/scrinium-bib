# Scrinium Bib

[![Rust 行カバレッジ（Linux，最終成功日付き）](https://raw.githubusercontent.com/hkrkizum/scrinium-bib/coverage/coverage.svg)](https://github.com/hkrkizum/scrinium-bib/blob/coverage/summary.md)

Scrinium Bib は，Windows・Linux 向けの文献管理アプリです。手元の論文や PDF を検索し，研究ごとに結果を比較して，Word・LibreOffice Writer・Quarto の原稿に引用できます。多言語モデルを有効にすると，日本語の問いから英語の論文も探せます。

[配布版をダウンロード](https://github.com/hkrkizum/scrinium-bib/releases/latest) · [インストール](docs/installation-ja.md) · [はじめての Scrinium Bib](docs/getting-started-ja.md) · [文献検索と自然言語処理](docs/search-ja.md) · [マニュアル一覧](docs/README.md) · [開発に参加する](docs/development-ja.md) · [不具合の報告・機能の提案](https://github.com/hkrkizum/scrinium-bib/issues)

> [!WARNING]
> **Scrinium Bib は現在 Alpha 版です。** 破壊的変更を継続しており，更新後に従来の設定やプロジェクト，仮引用の記法をそのまま使えなくなる場合があります。更新前に[完全バックアップ](docs/settings-ja.md#手動で完全保存する)を作成し，対象外の原稿や設定も[別途保管](docs/settings-ja.md#原稿と執筆先を移す)してください。
>
> **v0.13.3 への更新**　v0.13.1・v0.13.2 のライブラリと意味検索用の索引はそのまま使えます。書誌検索用の索引は初回に自動で作り直すため，文献が多いとライブラリを開くのに時間がかかる場合があります。v0.13.0 からはライブラリ本体の形式を維持し，意味検索用の索引だけを更新します。v0.12.0 のライブラリを開くと，データベース形式が 9 から 17 に更新されます。更新後のファイルは旧版で開けません。[移行前の準備と旧版に戻す手順](docs/distribution-ja.md#旧版からの更新)を確認してください。

![左でコレクションやタグを選び，中央の文献一覧から「森林の観察」を開いた画面。右に添付 PDF，引用 ID，著者，掲載誌，DOI，抄録が表示されます](docs/images/library-lancet.png)

| やりたいこと | 最初の操作 |
| --- | --- |
| 論文を集める | 「取込」で [EndNote XML・RIS・NBIB・BibTeX](docs/library-guide-ja.md) を開き，重複候補を確認します。 |
| 手元の論文を絞り込む | 文献一覧で Ctrl+F を押します。出版年や著者，PDF の有無を組み合わせるには [Ctrl+Shift+F](#文献を検索する) を使います。 |
| 英語の論文を日本語で探す | 「研究プロジェクト」→「文献・PDF 検索」で[意味検索を試します](#自然言語処理で次に読む論文を探す)。 |
| 添付 PDF から記述を探す | 同じ検索画面で「PDF 本文」と「語句」を選び，[抜粋から該当ページを開きます](docs/search-ja.md#pdf-の原文に戻る)。 |
| 複数の論文を比較する | 文献にチェックを付け，左の「研究プロジェクト」で[研究ノートを作ります](docs/getting-started-ja.md#研究ノートを作る)。 |
| PDF と研究表を並べる | 各画面の「タブに移す」を押し，[左右に分割](docs/library-guide-ja.md#開いた画面をタブに残す)します。 |
| 原稿に引用する | 上部の「執筆先」を設定し，文献の行を選んで [Ctrl+Shift+C](#プロジェクトで引用を管理する) を押します。 |

## ダウンロードと起動

[GitHub Releases](https://github.com/hkrkizum/scrinium-bib/releases/latest) から，お使いの OS に合う配布ファイルと，名前の末尾に `.sha256` が付いた検証用ファイルを取得します。[SHA-256 を確認](docs/installation-ja.md#アプリを起動する)してください。Windows ではインストーラと ZIP のどちらかを選べます。

| 対象 | 配布ファイル | 起動方法 |
| --- | --- | --- |
| [Windows 11 x64・インストーラ](docs/installation-ja.md#windows) | `scrinium-bib-x86_64-pc-windows-gnu-setup.exe` | インストール後，スタートメニューから起動 |
| [Windows 11 x64・単体版](docs/installation-ja.md#windows) | `scrinium-bib-x86_64-pc-windows-gnu.zip` | 展開して `scrinium-bib.exe` を起動 |
| [Ubuntu 22.04・24.04 x64](docs/installation-ja.md#linux) | `scrinium-bib-x86_64-unknown-linux-gnu.tar.gz` | 展開して `scrinium-bib` を起動 |

PDF ビューアーと原稿プレビューは本体に組み込まれています。Word のアドインも LibreOffice の拡張機能も不要です。

Linux 版はキーボード処理を内蔵しています。実行には glibc 2.35 以降，システムの XCB と描画環境を使います。[Ubuntu・WSL2 の起動手順](docs/installation-ja.md#linux)を確認してください。

## 最初の文献を登録して引用する

[画面を見ながら練習する](docs/getting-started-ja.md)ときは，見本の論文「森林の観察」を使えます。手入力と [BibTeX ファイルの取込](docs/getting-started-ja.md#ファイルから試す)のどちらでも，参考文献を 1 件コピーするところまで試せます。

1. 起動画面で「新規作成」を選び，ライブラリの保存場所を指定して「作成して開く」を押します。
2. 「文献を登録」で表題を入力し，「登録する」を押します。原稿で文献を指定する引用 ID は自動で決まります。読みやすい[引用ラベル](docs/writing-ja.md#引用-id-とラベルを使い分ける)には日本語も使えます。手元の文献データは「取込」から[まとめて登録](docs/library-guide-ja.md)できます。
3. 一覧で文献の行を選び，右の「文献詳細」で内容を確認します。「PDF を追加」から論文のファイルを添付できます。
4. 参考文献を 1 件貼り付けるには，「文献詳細」の「出力」でスタイルを選び，参考文献の「コピー」を押します。複数件をまとめるには，上部の[「引用・文献表」](docs/output-styles-ja.md)を使います。

## 文献を検索する

見本の「森林の観察」を登録したら，左で「すべての文献」を選び，Ctrl+F で一覧の検索欄に移ります。「表題」を選んで `森林` と入力し，Enter を押します。

複数の条件を指定するには **Ctrl+Shift+F** で「詳細検索」を開きます。「検索式を直接入力」に次の 1 行を貼り付け，「検索」を押してください。

```text
title:森林 AND author:青木 AND year:2020..2024 AND doi:"" AND pdf:no
```

2020～2024 年に出版された青木の文献で，表題に「森林」を含み，DOI が空欄で PDF も未添付のものが残ります。見本に PDF を添付した後は `pdf:no` を `pdf:yes` に変更します。よく使う[検索式](docs/library-guide-ja.md#検索式を直接入力する)は「名前を付けて保存」で登録できます。

**PDF の中身を探すには**，左の「研究プロジェクト」→「検索と分析」→「文献・PDF 検索」を開きます。研究を作る前でも使えます。「ライブラリ全体」「PDF 本文」「語句」で本文中の表現を検索し，抜粋を押すとそのページが開きます。初回は文字の読み取りに時間がかかります。画像だけのページには文字認識を行いません。

## 自然言語処理で次に読む論文を探す

[英語の見本文献 3 報で試す](docs/search-ja.md)か，手元の論文を使います。「文献・PDF 検索」で「ライブラリ全体」と「タイトル・抄録」を選び，次の方法を試してください。検索と推論は端末内で行います。

| やりたいこと | 方法 | 入力例 |
| --- | --- | --- |
| 原文に特定の表現があるか調べる | 語句 | `resistance training` |
| 英単語の出現頻度や珍しさで候補を並べる | BM25 | `exercise sleep` |
| 言葉や言語が違っても近い内容を探す | 意味 | `高齢者の筋力を高める運動` |
| 専門用語の一致と意味の近さを両方生かす | 統合 | `高齢者の筋力 resistance training` |

「語句」と BM25 はすぐに使えます。「意味」を使うには，[標準モデルとトークナイザー](docs/installation-ja.md#学習済みモデルのダウンロード)を同じフォルダーに置きます。RTen E5 small INT8 は約 129 MiB で，Python は不要です。「設定」→「検索・推薦」でフォルダーを指定し，「検証・試行」→[「索引を作成・再開して有効化」](docs/installation-ja.md#意味検索を有効にする)と進みます。

初回は「意味」で検索し，候補の横に類似度 `cos` が表示されることを確認します。「統合」はモデルを使えない場合も BM25 で候補を返します。気になる論文があれば抄録や本文を確認し，文献詳細の[「類似文献」](docs/search-ja.md#気に入った論文から探す)で次の 1 報を探せます。

## 研究ごとに論文を比較する

[研究プロジェクト](docs/research-ja.md)では，論文ごとに問いや気づき，測定値を記録できます。同じ論文を複数の研究に追加しても，判定やメモは研究ごとに残ります。書誌と添付 PDF は共通です。

![森林調査ノートの表。文献ごとに一次判定，問い，気づき，自由記述を並べて比較](docs/images/research-table.png)

- [表・ボード・比較表](docs/research-ja.md#表示を保存する)を切り替えて論文を見比べ，[根拠となった PDF のページ](docs/research-ja.md#pdf-を見ながら値と根拠を記録する)に戻れます。
- [レビューの選別と集計](docs/research-ja.md#システマティックレビューを進める)では，検索元，重複，除外理由を記録し，PRISMA の集計から各文献を確認できます。
- [文献マップとテーマ分類](docs/research-ja.md#文献マップからテーマを見つけて記録する)で内容が近い論文を見比べ，確認したテーマを研究の項目に保存できます。

## プロジェクトで引用を管理する

研究で「採用」にした文献も，原稿で引用するときに執筆先へ登録します。画面上部の「執筆先」→「新規プロジェクト…」（Ctrl+Shift+N）でプロジェクトを作成します。文献の行を選んで **Ctrl+Shift+C** を押し，コピーの成功を確認してから原稿の引用位置に Ctrl+V で貼り付けます。

Word・Writer の標準では `[[cite:ID--青木2024]]` の形で貼り付けます。`[@memo]` のようなメモは本文に残ります。「執筆先」→「仮引用の記法…」で[記法を変更](docs/writing-ja.md#仮引用の記法を選ぶ)できます。Quarto の初期設定は `[@ID]` です。[日本語のラベルを付ける方法](docs/writing-ja.md#日本語文献を-quarto-2-で使う)もあります。`ID` には文献ごとに異なる英数字が入るので，コピーした文字列をそのまま使ってください。

| 執筆環境 | 作成時に指定するもの | 引用の確認方法 |
| --- | --- | --- |
| [Word](docs/writing-ja.md#保存した-docx-と-odt-を整形する)・[LibreOffice Writer](docs/writer-ja.md) | 「原稿ファイル」で保存済みの DOCX・ODT を選択 | コピーした文献はプロジェクトに登録されます。原稿を保存し，「執筆先」→「原稿プレビュー…」で整形結果を確認します。提出用の原稿や PDF は別名で書き出します。 |
| [Quarto](docs/writing-ja.md#quarto-の執筆先を設定する) | 新規または既存の CSL JSON・BibTeX・BibLaTeX 書誌 | 「執筆中」はコピー時に書誌が更新されます。`.qmd` の `bibliography` にその書誌を指定し，「本文と照合」で登録漏れを確認します。 |

一覧で Ctrl+C を押すと，[設定した形式で引用 ID をコピー](docs/settings-ja.md#入力と再利用)します。この操作ではプロジェクトに文献は追加されません。

操作を探すには，ライブラリ画面で **Ctrl+Shift+P** を押し，コマンドパレットに「原稿」などと入力します。[ショートカットキー一覧](docs/library-guide-ja.md#ショートカットキーを確認する)は Ctrl+K に続けて Ctrl+S を押すと開きます。ここでは初期設定のキーを示しています。

[原稿プレビュー](docs/writing-ja.md#書きながら引用を確認する)では，保存した原稿の引用と文献一覧を確認できます。未解決の引用は[点検・一括修復](docs/writing-ja.md#引用をまとめて点検して修復する)で対応を指定します。

## 文献を整理する

- **[取込と重複確認](docs/library-guide-ja.md)**　EndNote XML，RIS，PubMed NBIB，BibTeX の取込前に，重複候補や変更箇所を確認できます。オンラインで DOI や PMID から書誌情報も取得できます。
- **[分類と検索](docs/library-guide-ja.md#検索式を直接入力する)**　コレクション，タグ，著者，出版年，抄録，PDF の有無などで絞り込み，表示列や複数列の並び順と一緒に[保存](docs/writing-ja.md#検索範囲と列を保存する)できます。
- **[PDF の管理](docs/library-guide-ja.md#pdf-を添付して読む)**　ファイルをライブラリにコピーするか，元の場所へリンクします。内蔵ビューアーで文字を検索・選択してコピーできます。
- **[出力スタイル](docs/style-editing-ja.md)**　APA や NLM/Vancouver などの見本を比較し，CSL スタイルを追加できます。文献表は TXT，HTML，RTF にも書き出せます。
- **[表示設定](docs/settings-ja.md#画面の配色を変更する)**　ライトとダークを切り替え，フォント，文字サイズ，一覧の行の高さを調整できます。

文献の登録・検索，PDF の閲覧，同梱のスタイルでの整形はオフラインで行えます。

## データを保護する

「設定」→「バックアップ」で自動保存先を指定します。**自動保存には PDF 本体が含まれません。** 画面上部の「バックアップ」で[完全バックアップ](docs/settings-ja.md#手動で完全保存する)を作成し，外部リンク先を含む PDF の回収結果を確認してください。

自動保存を有効にすると，研究の判定やメモ，索引化した PDF の本文も保存されます。保存先の共有範囲にご注意ください。

原稿，Quarto の書誌ファイル，執筆先の登録情報，追加したスタイルや誌名辞書は完全バックアップの対象外です。[別の場所に移すときの手順](docs/settings-ja.md#原稿と執筆先を移す)に沿って別途保管してください。

## 開発と貢献

[パフォーマンス測定ガイド](docs/performance-ja.md)では，[GitHub Actions の公開結果](https://github.com/hkrkizum/scrinium-bib/actions/workflows/performance.yml)の読み方，検索速度の比較，画面を閉じた後のメモリ使用量の調べ方を説明しています。

[開発者マニュアル](docs/development-ja.md) に，Rust の開発環境，ビルド，テスト，プルリクエストの手順をまとめています。文献の登録や研究の操作は，[画面を起動せずに検査](docs/development-ja.md#画面を使わずにサービスを検査する)できます。

修正や機能追加は作業ブランチから提案してください。不具合の報告には OS，アプリのバージョン，再現手順を添え，研究データや個人情報は取り除いてください。

## ライセンス

アプリ本体は [MIT ライセンス](LICENSE) です。同梱の [CSL スタイルと言語データ](crates/reference-citation/assets/NOTICE.txt) には CC BY-SA 3.0 が適用されます。本体，CSL，PDF 閲覧用の Hayro，原稿のページ表示と PDF 出力に使う WordCraft などの権利表示は，「ライブラリ」→「OSSライセンス」で検索・コピーできます。
