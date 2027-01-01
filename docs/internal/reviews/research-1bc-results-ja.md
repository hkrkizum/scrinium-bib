# 研究プロジェクトの画面と比較表を検証する

[要求仕様](../plans/research-requirements-ja.md) · [計画](../plans/research-plan-ja.md) · [操作例](../../research-ja.md) · [設計と依存方向](../../architecture-ja.md#研究プロジェクトの判定と共有文献)

## 今回の範囲

段階 1B では研究ウィンドウから，空の研究と選択中の文献を含む研究を作れる。左の入口から研究を開く。7 種類のテンプレートは編集可能な初期項目とビューを設定する。判定の変更理由を記録し，研究から外した文献の履歴も確認できる。執筆先への転送は今回の範囲に含めない。

段階 1C では 8 種類の型と単位を設定し，Table のセル，Board のカード，Matrix のセルを通じて同じ値を確認・更新できる。Board のグループを変更するには，カードから判定または項目値を編集する。列，絞り込み，優先順付きソート，グループはビューごとに保存する。AT-02 のうち Dashboard の集計は段階 3 に残る。

## テストで確認する境界

| 経路 | 検証すること |
| --- | --- |
| [研究への参加](../../../crates/reference-storage/tests/research.rs) | 別研究の判定，ごみ箱，重複統合，取り外しと再参加。書誌と PDF を共有しても判定は独立する |
| [項目とビューの保存](../../../crates/reference-storage/tests/worksheet.rs) | 改名や表示切替，競合，研究をまたぐ参照，取り外し済みの値を含む型変更，ビュー削除，再接続とバックアップ |
| [画面からの入力](../../../crates/scrinium-bib/src/ui/research/worksheet_tests.rs) | 入力と保存，表示形式の切り替え，並べ替えと絞り込みの往復 |
| [Linux の画面操作](../../../crates/scrinium-e2e/src/pages/research.rs) | 研究の作成，選択からの追加，理由なしの除外拒否，採用，対象者数 120 の読戻し，項目とビューの追加，再起動後の値 |
| [データ移行](../../../crates/reference-storage/tests/migration.rs) | v0.12.0 のスキーマ 9，段階 1A のスキーマ 10 からスキーマ 11 へ更新する |

開発版で開いたライブラリは v0.12.0 では開けない。稼働中のライブラリは検証に使わない。研究の履歴と独自項目は書誌の完全削除後も残る。取り外しと完全消去を混同しないよう[利用上の注意](../../research-ja.md#どこまで共有されるか)を参照。

## 実際の論文を開いたときの回帰試験

評価用に作ったライブラリの DB を複製し，Linux の仮想画面で運動生理学・生化学の 50 件を開いた。Table と Matrix では当初，列が画面外まではみ出しても「右へ」が動かなかった。スクロール枠直下のコンテナに，描画する列の合計幅を設定した。修正後は左右に移動し，元の位置へ戻ることを確認した。Board を含め，最初の 32 件と残り 18 件のページを切り替えた。

セルを開いて PMCID をコピーし，並べ替え後の順序と照合した。Table では 1，33，50 件目がそれぞれ PMC11668014，PMC11123260，PMC11210695 で，Matrix は PDF ページ数順のため先頭が PMC10977812 となった。CI の回帰試験では実論文を外部から取得せず，生成した書誌と対象者数の列を使う。

## 制約と次の検証

- 現在の取り込み単位は一覧の選択文献。コレクションの将来の増減には追従しない。
- 設定の反映時に研究の行を読み込み，絞り込みと並べ替えを適用してから 32 件ずつ表示する。大きな研究での端末別の応答時間とメモリ上限は未測定。
- PDF の根拠位置，二次選別，集計は後続の作業。今回の論文検索は製品と分離した実験であり，モデルの配布や自動取得を伴わない。

## 公開論文を使う 2 種類の検証

[収集条件と出典](../research/research-oa-ja.md)を共通にした。GUI を試すには[完全バックアップの作成と復元](../research/research-oa-library-ja.md)を使う。研究ごとの 50 件を既存の文献と混ぜずに開ける。

順位や速度を測るには[モデルの再現手順](../research/research-specter-ja.md)を使う。収集と推論が完了したら，次のコマンドで同じフォルダーに `evaluation.sqlite3` を作れる。既存のファイルは上書きしない。

```sh
python3 -B -m unittest discover -s experiments/oa52
python3 -B experiments/oa52/package_db.py ../scrinium-oa52
```

評価専用 DB には `papers`（書誌，PDF の相対パスとハッシュ），`pages`（ページ別本文），`credits`（著作表示），`topics` と `relevant`（設問と判定），`embeddings` と `query_embeddings`（モデルと用途別のベクトル），`embedding_runs`（推論条件）を収録する。PDF ファイルは `pdf/` に置く。アプリのライブラリとしては開けない。

```sql
SELECT p.field, count(DISTINCT p.id) AS papers, count(*) AS pages
FROM papers p JOIN pages g ON g.paper_id = p.id
GROUP BY p.field;
```
