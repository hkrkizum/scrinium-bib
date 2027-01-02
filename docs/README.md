# Scrinium Bib マニュアル

このマニュアルは v0.13.3（Alpha）向けです。[インストール](installation-ja.md) · [学習済みモデルのダウンロードと配置](installation-ja.md#学習済みモデルのダウンロード) · [旧版からの更新](distribution-ja.md#旧版からの更新) · [開発環境](development-ja.md)

| 目的 | 使う場所 | 保存されるもの |
| --- | --- | --- |
| 気になる論文をまとめる | 左の[コレクションとタグ](library-guide-ja.md#文献を登録して分類する) | ライブラリ内の分類 |
| 書誌や PDF 本文から探す | [文献一覧と文献・PDF 検索](search-ja.md) | 詳細検索で名前を付けた検索式 |
| 同じ条件で探し直す | 左の[保存ビュー](writing-ja.md#検索範囲と列を保存する) | 検索条件，表示列，並び順 |
| 論文を読み比べる | 左の[研究プロジェクト](research-ja.md) | 研究別の判定，メモ，値，根拠ページ |
| 原稿に引用する | 上部の[執筆先](writing-ja.md) | 原稿や書誌ファイルと文献の対応 |

## はじめて使う

[はじめての Scrinium Bib](getting-started-ja.md) では，架空の論文「森林の観察」を使い，登録から引用までを画面付きで案内します。手元に論文や PDF がなくても始められます。

1. [ライブラリを作る](getting-started-ja.md#ライブラリを作る) → [手入力またはファイルから登録する](getting-started-ja.md#文献を登録する)
2. [登録した論文を検索し，参考文献をメモ帳に貼り付ける](getting-started-ja.md#参考文献をコピーする)
3. [Word・Writer で仮引用を整形する](getting-started-ja.md#word-と-writer-で引用する) または [Quarto で書誌を自動更新する](getting-started-ja.md#quarto-で引用する)

ライブラリ画面で操作を探すには Ctrl+Shift+P でコマンドパレットを開きます。新しい執筆プロジェクトは Ctrl+Shift+N で作成できます。[ショートカットキー一覧](library-guide-ja.md#ショートカットキーを確認する)を開くには，Ctrl+K に続けて Ctrl+S を押します。マニュアルでは初期設定のキーを示します。

## 文献を検索する

[文献検索と自然言語処理を試す](search-ja.md)では，英語の抄録がある見本文献を使い，同じライブラリで検索対象と方法を切り替えます。研究は未作成でも構いません。

- [出版年や DOI の有無で絞る](library-guide-ja.md#検索式を直接入力する) · [語句検索と BM25 を比べる](search-ja.md#英語のキーワードで探す)
- [日本語の問いで英語の抄録を探す](search-ja.md#日本語の問いから候補を見つける) · [類似文献を探す](search-ja.md#気に入った論文から探す)
- [PDF の原文に戻る](search-ja.md#pdf-の原文に戻る) · [見つからないとき](search-ja.md#見つからないとき)

## 研究のために論文を比較する

[研究プロジェクト](research-ja.md)では，同じ論文を複数の研究に追加し，研究ごとに独自の項目を設けて比較できます。旧版のライブラリを使う場合は，[更新前の準備](distribution-ja.md#旧版からの更新)を済ませてください。

- [1 件の文献で研究ノートを試す](getting-started-ja.md#研究ノートを作る) · [表，ボード，比較表を使い分ける](research-ja.md#表示を保存する)
- [PDF 全文を検索する](research-ja.md#pdf-本文だけにある語句を探す) · [値と原文を一緒に記録する](research-ja.md#pdf-を見ながら値と根拠を記録する)
- [日本語で英語の文献を探す](research-ja.md#日本語で英語の論文を探す) · [モデルを設定する](research-ja.md#モデルを設定する) · [文献マップを読む](research-ja.md#文献マップからテーマを見つけて記録する)
- [レビューで選別する](research-ja.md#システマティックレビューを進める) · [測定値とバイアスリスクを記録する](research-ja.md#群別の測定値とバイアスリスクを記録する) · [PRISMA 集計を確認する](research-ja.md#集計から該当する報告へ戻る)

## 原稿に引用を入れる

原稿ごとに文献を管理するには，画面上部で「執筆先」を選びます。[一覧で文献の行を選んで Ctrl+Shift+C](library-guide-ja.md#一覧から原稿に引用する) を押し，原稿に貼り付けます。入力済みの仮引用や書誌を使う場合は，下の表から該当する手順を開いてください。

参照切れがあれば[引用をまとめて点検して修復](writing-ja.md#引用をまとめて点検して修復する)できます。投稿後の変更を追うには[投稿時の記録と改訂版の比較](writing-ja.md#投稿時の記録を残して改訂後や別の端末で比較する)を使います。

Word・Writer の標準は `[[cite:ID--青木2024]]`，Quarto の初期設定は `[@ID]` です。[引用 ID とラベル](writing-ja.md#引用-id-とラベルを使い分ける)を確認し，実際の文字列はアプリからコピーしてください。旧版の原稿は[更新手順](distribution-ja.md#旧版からの更新)に沿って文献との対応を確かめてください。

| 使うアプリ | 始める | 確認して提出する |
| --- | --- | --- |
| Word | [DOCX を登録する](writing-ja.md#保存した-docx-と-odt-を整形する) · [既存の仮引用に文献を登録する](writing-ja.md#原稿の仮引用と登録した文献を照合する) | [原稿プレビュー](writing-ja.md#書きながら引用を確認する) · [出力形式の選択](writing-ja.md#原稿の出力形式を選ぶ) |
| LibreOffice Writer | [ODT を登録する](writer-ja.md) · [旧拡張で作成した原稿の扱い](writer-ja.md#既存の-odt-を登録できないとき) | [保存した原稿を確認する](writing-ja.md#書きながら引用を確認する) · [ODT・PDF を別名で書き出す](writer-ja.md#別名で書き出す) |
| Quarto | [新しい書誌を作る](writing-ja.md#quarto-の執筆先を設定する) · [既存の書誌を使う](writing-ja.md#既存の書誌から始める) · [日本語ラベルと Lua フィルター](writing-ja.md#日本語文献を-quarto-2-で使う) | [本文と書誌を照合する](writing-ja.md#本文と照合する) · [校正・投稿時の書誌を管理する](writing-ja.md#校正と投稿時の書誌を管理する) |

**整形した文字列だけを貼る場合**は，執筆先を作らずに[文献詳細の「出力」](output-styles-ja.md#文献詳細で書式を試す)からコピーできます。複数の引用位置や参照ページを手で指定する場合は，[引用リスト](writing-ja.md#引用リストを保存する)を使います。

## ライブラリを使う

| やりたいこと | 手順 |
| --- | --- |
| ライブラリを作る，移す | [初期設定](settings-ja.md) · [保存場所の変更](settings-ja.md#保存場所を変更する) · [原稿と執筆先の移行](settings-ja.md#原稿と執筆先を移す) |
| 文献を取り込む | [ファイルの取込](library-guide-ja.md) · [DOI・PMID から取得](library-guide-ja.md#doi-や-pmid-から-1-件取得する) · [重複の確認](library-guide-ja.md#登録済みの重複文献を確認する) |
| 文献を整理する | [登録と分類](library-guide-ja.md#文献を登録して分類する) · [コレクションとタグの並べ替え](library-guide-ja.md#コレクションとタグを並べ替える) · [ごみ箱から戻す](library-guide-ja.md#ごみ箱から文献を戻す) |
| 文献を探して並べる | [検索式の例](library-guide-ja.md#検索式を直接入力する) · [複数列での並べ替え](library-guide-ja.md#列見出しで並べ替える) · [保存ビュー](writing-ja.md#検索範囲と列を保存する) |
| 一覧の操作や見た目を変える | [ショートカット](library-guide-ja.md#ショートカットキーを確認する) · [右クリック](library-guide-ja.md#右クリックで操作する) · [表示列とパネル](library-guide-ja.md#表示項目とパネルの幅) · [配色](settings-ja.md#画面の配色を変更する) · [フォント](settings-ja.md#画面のフォントを変更する) |
| PDF を読む，リンクを直す | [添付と閲覧](library-guide-ja.md#pdf-を添付して読む) · [添付の点検と外部リンクの修復](library-guide-ja.md#添付の点検と外部リンクの一括修復) |
| 投稿先の書式に合わせる | [スタイルの検索と編集](style-editing-ja.md) · [誌名辞書](style-editing-ja.md#誌名辞書で略称を使い分ける) · [投稿前の全件確認](output-styles-ja.md#投稿前に全件を確認する) |
| 文献表や書誌をまとめて出力する | [引用と参考文献](output-styles-ja.md) · [Quarto 向けの一括出力](writing-ja.md#quarto-で引用する) · [書誌の自動更新](writing-ja.md#書誌ファイルを最新に保つ) |
| データを保護する | [自動保存と完全バックアップ](settings-ja.md#自動保存と完全バックアップ) · [保存結果の検証](settings-ja.md#前回の完全保存を検証する) · [別の場所への復元](settings-ja.md#別の場所へ復元する) |

## 開発に参加する

- [品質検査の手引き](qa-ja.md) · [パフォーマンス測定と結果の読み方](performance-ja.md)
- [各クレートの役割と依存方向](architecture-ja.md) · [画面を使わずにサービスを検査する](development-ja.md#画面を使わずにサービスを検査する)
- [開発環境の準備とテスト](development-ja.md) · [変更の提出とプルリクエスト](development-ja.md#変更を提出する)
- [デスクトップ版の E2E テスト](development-ja.md#実際のウィンドウで一連の操作を検査する) · [DOCX・ODT の検証](development-ja.md#原稿ファイルを検証する)
- [配布物の検査](distribution-ja.md#開発環境で検証する) · [リリース手順](distribution-ja.md#リリースを公開する)

設計の経緯，計測結果や旧版の試作は，[内部資料の一覧](internal/README.md)を参照してください。

## 以前の版

[v0.13.2 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.13.2/docs) · [v0.13.1 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.13.1/docs) · [v0.13.0 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.13.0/docs) · [v0.12.0 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.12.0/docs) · [v0.11.5 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.11.5/docs) · [v0.10.5 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.10.5/docs) · [v0.10.4 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.10.4/docs) · [v0.10.3 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.10.3/docs) · [v0.10.2 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/44697d3281248fa5dbf4c02ccdd55501a887bbc9c2cce16893ec7b05558b84f5/docs)

[v0.9.0 のマニュアル](https://github.com/hkrkizum/scrinium-bib/tree/v0.9.0/docs) · [v0.9.0 の Writer 拡張機能](https://github.com/hkrkizum/scrinium-bib/blob/v0.9.0/docs/writer-ja.md)
