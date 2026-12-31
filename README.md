# Scrinium Bib

Scrinium Bib は，論文や書籍の書誌情報と PDF を手元の PC で管理する，Windows・Linux 向けの文献管理アプリです。Word・LibreOffice Writer では原稿を保存するたびに引用と文献一覧を確認でき，Quarto では引用をコピーするとプロジェクトの書誌が更新されます。

[配布版をダウンロード](https://github.com/hkrkizum/scrinium-bib/releases/latest) · [はじめての Scrinium Bib](docs/getting-started-ja.md) · [マニュアル一覧](docs/README.md) · [開発に参加する](docs/development-ja.md) · [不具合の報告・機能の提案](https://github.com/hkrkizum/scrinium-bib/issues)

> [!WARNING]
> **Scrinium Bib は現在 Alpha 版です。** 破壊的変更を継続しており，更新後に従来の設定やプロジェクト，仮引用の記法をそのまま使えなくなる場合があります。更新前に[完全バックアップ](docs/settings-ja.md#手動で完全保存する)を作成し，対象外の原稿や設定も[別途保管](docs/settings-ja.md#原稿と執筆先を移す)してください。
>
> **v0.13.0 への更新**　v0.12.0 のライブラリを開くと，データベース形式が 9 から 17 に更新されます。更新後のファイルは旧版で開けません。[移行前の準備と旧版に戻す手順](docs/distribution-ja.md#旧版からの更新)を確認してください。

v0.13.0 では，[研究プロジェクト](docs/research-ja.md)に論文を集め，独自項目での比較，PDF の根拠ページの記録，論文の選別，PRISMA 集計ができます。[文献マップ](docs/research-ja.md#研究の文献を分析する)から次に読む論文を探せます。[意味検索](docs/research-ja.md#モデルを設定する)は任意で，標準の RTen INT8 なら Python のインストールは不要です。

v0.12.0 以降は，各文献に[固定の引用 ID](docs/writing-ja.md#引用-id-とラベルを使い分ける)を発行し，日本語の引用ラベルを付けられます。旧版の手順は [v0.12.0 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.12.0/docs)を参照してください。以前の原稿を使うときは，[更新手順と互換性](docs/distribution-ja.md#旧版からの更新)をご確認ください。[旧 Writer 拡張機能](https://github.com/hkrkizum/scrinium-bib/tree/v0.9.0/docs)で挿入した引用は自動変換されません。

![コレクションとタグ，複数列で並べ替えた文献一覧，選択した論文の著者・掲載誌・DOI・抄録](docs/images/library-lancet.png)

原稿の引用キーが見つからないときは，[引用の点検・一括修復](docs/writing-ja.md#引用をまとめて点検して修復する)で対応する文献を指定できます。[投稿前チェックで記録を保存](docs/writing-ja.md#投稿時の記録を残して改訂後や別の端末で比較する)すると，改訂後の書誌や引用位置との差を確認できます。

## ダウンロードと起動

[GitHub Releases](https://github.com/hkrkizum/scrinium-bib/releases/latest) から，お使いの OS に合う配布ファイルと，名前の末尾に `.sha256` が付いた検証用ファイルを取得します。[SHA-256 を確認](docs/distribution-ja.md#アプリを起動する)してください。Windows ではインストーラと ZIP のどちらかを選べます。v0.11.2 以前の Windows 版は ZIP のみです。

| 対象 | 配布ファイル | 起動方法 |
| --- | --- | --- |
| [Windows 11 x64・インストーラ](docs/distribution-ja.md#windows) | `scrinium-bib-x86_64-pc-windows-gnu-setup.exe` | インストール後，スタートメニューから起動 |
| [Windows 11 x64・単体版](docs/distribution-ja.md#windows) | `scrinium-bib-x86_64-pc-windows-gnu.zip` | 展開して `scrinium-bib.exe` を起動 |
| [Ubuntu 22.04・24.04 x64](docs/distribution-ja.md#linux) | `scrinium-bib-x86_64-unknown-linux-gnu.tar.gz` | 展開して `scrinium-bib` を起動 |

PDF ビューアーと原稿プレビューは本体に組み込まれています。Word のアドインも LibreOffice の拡張機能も不要です。

Linux 版はキーボード処理を内蔵しています。実行には glibc 2.35 以降，システムの XCB と描画環境を使います。[Ubuntu・WSL2 の起動手順](docs/distribution-ja.md#linux)を確認してください。

## 最初の文献を登録して引用する

[画面を見ながら練習する](docs/getting-started-ja.md)ときは，見本の論文「森林の観察」を使えます。手入力と [BibTeX ファイルの取込](docs/getting-started-ja.md#ファイルから試す)のどちらでも，参考文献を 1 件コピーするところまで試せます。

1. 起動画面で「新規作成」を選び，ライブラリの保存場所を指定して「作成して開く」を押します。
2. 「文献を登録」で表題を入力し，「登録する」を押します。原稿で文献を指定する引用 ID は自動で決まります。読みやすい[引用ラベル](docs/writing-ja.md#引用-id-とラベルを使い分ける)には日本語も使えます。手元の文献データは「取込」から[まとめて登録](docs/library-guide-ja.md)できます。
3. 一覧で文献の行を選び，右の「文献詳細」で内容を確認します。「PDF を追加」から論文のファイルを添付できます。
4. 参考文献を 1 件貼り付けるには，「文献詳細」の「出力」でスタイルを選び，参考文献の「コピー」を押します。複数件をまとめるには，上部の[「引用・文献表」](docs/output-styles-ja.md)を使います。

### プロジェクトで引用を管理する

画面上部の「執筆先」→「新規プロジェクト…」（Ctrl+Shift+N）でプロジェクトを作成します。文献の行を選んで **Ctrl+Shift+C** を押し，原稿の引用位置に Ctrl+V で貼り付けます。

Word・Writer の標準では `[[cite:ID--青木2024]]` の形で貼り付けます。`[@memo]` のようなメモは本文に残ります。「執筆先」→「仮引用の記法…」で[記法を変更](docs/writing-ja.md#仮引用の記法を選ぶ)できます。Quarto の初期設定は `[@ID]` です。[日本語のラベルを付ける方法](docs/writing-ja.md#日本語文献を-quarto-2-で使う)もあります。`ID` には文献ごとに異なる英数字が入るので，コピーした文字列をそのまま使ってください。

| 執筆環境 | 作成時に指定するもの | 引用の確認方法 |
| --- | --- | --- |
| [Word](docs/writing-ja.md#保存した-docx-と-odt-を整形する)・[LibreOffice Writer](docs/writer-ja.md) | 「原稿ファイル」で保存済みの DOCX・ODT を選択 | コピーした文献はプロジェクトに登録されます。原稿を保存し，「執筆先」→「原稿プレビュー…」で整形結果を確認します。提出用の原稿や PDF は別名で書き出します。 |
| [Quarto](docs/writing-ja.md#quarto-の執筆先を設定する) | 新規または既存の CSL JSON・BibTeX・BibLaTeX 書誌 | 「執筆中」はコピー時に書誌が更新されます。`.qmd` の `bibliography` にその書誌を指定し，「本文と照合」で登録漏れを確認します。 |

一覧で Ctrl+C を押すと，[設定した形式で引用 ID をコピー](docs/settings-ja.md#入力と再利用)します。この操作ではプロジェクトに文献は追加されません。

操作を探すには，ライブラリ画面で **Ctrl+Shift+P** を押し，コマンドパレットに「原稿」などと入力します。[ショートカットキー一覧](docs/library-guide-ja.md#ショートカットキーを確認する)は Ctrl+K に続けて Ctrl+S を押すと開きます。ここでは初期設定のキーを示しています。

## 文献を整理する

- **[取込と重複確認](docs/library-guide-ja.md)**　EndNote XML，RIS，PubMed NBIB，BibTeX の取込前に，重複候補や変更箇所を確認できます。オンラインで DOI や PMID から書誌情報も取得できます。
- **[分類と検索](docs/library-guide-ja.md#検索式を直接入力する)**　コレクション，タグ，著者，出版年，抄録，PDF の有無などで絞り込み，表示列や複数列の並び順と一緒に[保存](docs/writing-ja.md#検索範囲と列を保存する)できます。
- **[PDF の管理](docs/library-guide-ja.md#pdf-を添付して読む)**　ファイルをライブラリにコピーするか，元の場所へリンクします。内蔵ビューアーで文字を検索・選択してコピーできます。
- **[出力スタイル](docs/style-editing-ja.md)**　APA や NLM/Vancouver などの見本を比較し，CSL スタイルを追加できます。文献表は TXT，HTML，RTF にも書き出せます。
- **[表示設定](docs/settings-ja.md#画面の配色を変更する)**　ライトとダークを切り替え，フォント，文字サイズ，一覧の行の高さを調整できます。

文献の登録・検索，PDF の閲覧，同梱のスタイルでの整形はオフラインで行えます。

## データを保護する

「設定」→「バックアップ」で自動保存先を指定します。**自動保存には PDF 本体が含まれません。** 画面上部の「バックアップ」で[完全バックアップ](docs/settings-ja.md#手動で完全保存する)を作成し，外部リンク先を含む PDF の回収結果を確認してください。

原稿，Quarto の書誌ファイル，執筆先の登録情報，追加したスタイルや誌名辞書は完全バックアップの対象外です。[別の場所に移すときの手順](docs/settings-ja.md#原稿と執筆先を移す)に沿って別途保管してください。

## 開発と貢献

[開発者マニュアル](docs/development-ja.md) に，Rust の開発環境，ビルド，テスト，プルリクエストの手順をまとめています。修正や機能追加は作業ブランチから提案してください。不具合の報告には OS，アプリのバージョン，再現手順を添え，研究データや個人情報は取り除いてください。

## ライセンス

アプリ本体は [MIT ライセンス](LICENSE) です。同梱の [CSL スタイルと言語データ](crates/reference-citation/assets/NOTICE.txt) には CC BY-SA 3.0 が適用されます。本体，CSL，PDF 閲覧用の Hayro，原稿のページ表示と PDF 出力に使う WordCraft などの権利表示は，「ライブラリ」→「OSSライセンス」で検索・コピーできます。
