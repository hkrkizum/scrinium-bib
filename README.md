# Scrinium Bib

Scrinium Bib は，論文や書籍の書誌情報と PDF を手元の PC で管理し，投稿先の書式に合わせて引用と参考文献を作成できるデスクトップアプリです。Windows と Linux で動作し，文献の登録，検索，PDF の閲覧，同梱の書式での出力はオフラインで行えます。

[最新版をダウンロード](https://github.com/hkrkizum/scrinium-bib/releases/latest) · [オンラインマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/main/docs) · [不具合の報告・機能の提案](https://github.com/hkrkizum/scrinium-bib/issues)

![左で分類を絞り込み，中央の文献一覧で選んだ論文の著者や掲載誌，DOI を右で確認する画面](docs/images/library-lancet.png)

## 主な機能

| 機能 | できること |
| --- | --- |
| 文献の取り込み | DOI や PMID から文献を取得できます。EndNote XML，RIS，PubMed NBIB，BibTeX を読み込み，重複候補や変更箇所を確認してから登録できます。 |
| 整理と検索 | タグとコレクションをよく使う順に並べられます。著者，出版年，抄録，PDF の有無などを組み合わせて検索し，複数列の並び順と表示列をまとめて保存できます。 |
| PDF の管理 | ファイルをライブラリにコピーするか，元の場所へリンクできます。内蔵ビューアで文字を検索してコピーできます。 |
| 引用と文献表 | 選んだ文献を APA や NLM/Vancouver などでプレビューし，本文引用や参考文献をコピーできます。独自の CSL スタイルの追加や，TXT，HTML，RTF への書き出しにも対応しています。 |
| 表示のカスタマイズ | [ライトとダーク](docs/settings-ja.md#画面の配色を変更する)を切り替え，フォント，文字サイズ，一覧の行の高さを調整できます。 |
| [LibreOffice Writer での執筆](docs/writer-ja.md) | Linux の Writer から文献を検索し，ODT の引用と文献一覧をまとめて編集できます。専用の拡張機能を使用します。 |
| [Word での執筆](docs/writing-ja.md#保存した-docx-を整形する) | 保存済みの DOCX を執筆先に設定し，文献を選んで `[@Aoki2024]` のような仮引用を貼り付けます。保存のたびに本文中の引用と文献一覧を確認できます。アドインなしで整形済みの DOCX や PDF を別名で書き出せます。 |
| [Quarto での執筆](docs/writing-ja.md#quarto-の執筆先を設定する) | 執筆先を選び，引用をコピーすると，そのプロジェクトの書誌に文献が追加されます。既存の CSL JSON，BibLaTeX，BibTeX からも開始でき，本文の引用と書誌を照合できます。 |

## ダウンロードと起動

[GitHub Releases](https://github.com/hkrkizum/scrinium-bib/releases/latest) から，お使いの OS に合うファイルと同名の `.sha256` を取得します。[検証と起動の手順](docs/distribution-ja.md) に従って SHA-256 を確認し，アーカイブを展開してください。

| 対象 | ダウンロードするファイル | 起動するファイル |
| --- | --- | --- |
| Windows 11 x64 | `scrinium-bib-x86_64-pc-windows-gnu.zip` | `scrinium-bib.exe` |
| Ubuntu 24.04 x64 | `scrinium-bib-x86_64-unknown-linux-gnu.tar.gz` | `scrinium-bib` |

Linux の LibreOffice Writer で執筆する場合は，同じリリースの `ScriniumWriter.oxt` と `ScriniumWriter.oxt.sha256` も入手し，[拡張機能を導入](docs/writer-ja.md)してください。

v0.5.3 以降は PDF ビューアを本体に組み込み，実行ファイル 1 個で配布します。旧版からの移行は [v0.5.2 からの更新](docs/distribution-ja.md#v052-からの更新)，Linux の描画環境やフォントは [Linux の起動手順](docs/distribution-ja.md#linux) を参照してください。

## 最初の文献を登録して引用する

1. 起動画面で「新規作成」を選び，ライブラリの保存場所を指定します。
2. 「文献を登録」で表題を入力し，「登録する」を押します。引用キーを空欄にすると自動生成されます。既存の書誌ファイルがあれば「取込」から[移行](docs/library-guide-ja.md)できます。
3. 文献一覧の行を選び，右側の「文献詳細」で登録内容を確認します。手元に PDF があれば「PDF を追加」で添付できます。
4. 「文献詳細」の「出力」で書式を確認し，参考文献の「コピー」を押して原稿に貼り付けます。複数件をまとめる場合は，上部の[「引用・文献表」](docs/output-styles-ja.md)を使います。

**自動バックアップには PDF 本体が含まれません。** 「設定」で自動保存先を指定し，PDF も保護するには画面上部の「バックアップ」から[手動の完全バックアップ](docs/settings-ja.md#手動で完全保存する)を作成してください。外部リンク先の PDF も対象です。

その他の操作は[マニュアル一覧](docs/README.md)を参照してください。

## 開発と貢献

修正や機能追加は作業ブランチからプルリクエストで提案してください。[開発者マニュアル](docs/development-ja.md) に，Rust の開発環境，ビルド，テスト，プルリクエストの手順をまとめています。不具合の報告には OS，アプリのバージョン，再現手順を添え，実際の研究データや個人情報は取り除いてください。

## ライセンス

アプリ本体は [MIT ライセンス](LICENSE) です。同梱の [CSL スタイルと言語データ](crates/reference-citation/assets/NOTICE.txt) には CC BY-SA 3.0 が適用されます。本体，CSL，PDF の描画に使う Hayro とそのフォントなどの権利表示は「ライブラリ」→「OSSライセンス」で検索・コピーできます。
