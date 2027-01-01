# 画面に依存しない操作の回帰試験と性能記録

[調査](headless-review-76-ja.md)と[実装計画](headless-plan-76-ja.md)の対応表。開発ブランチ `refactor/75-headless-services`，変更前は `5c5ea21`。節のバージョンは検証範囲を示す。配布版は変更していない。

## v0.13.2　原稿と実行先

- 二つの原稿の内容がそれぞれ最新でも，旧 API で別の原稿の確認結果を渡せることを再現した。[比較結果](../../crates/reference-runtime/src/services/operations/documents.rs)は原稿の版とプレビューを一体で保持する。新しい API では二つの結果を組み替えられない。読み直すときの取り違えや描画中の差し替えは[原稿試験](../../crates/reference-runtime/src/services/operations/documents/tests.rs)で検査する。
- 実行先の変更は[ホスト側](../architecture-ja.md#画面を持たないクライアントが指定するもの)で明示する。原稿のネイティブ形式の保存，ページの描画，PDF 出力は個別に可否を判断する。ワーカーの起動を禁止したホストで，代わりに現在のプロセスを起動することはない。
- [画面なしのクライアント](../../crates/reference-runtime/tests/indexing.rs)は文献登録から PDF 添付，抽出，索引更新までを通す。動作を制御できる試験用プロセスで，要求ごとの実行先と入出力を検査する。Python を利用する任意の推論方式には既存の Python 環境が必要になる。

## v0.13.3　並行実行と復旧

[索引の待ち行列](../../crates/reference-runtime/src/services/semantic/jobs.rs)で，ライブラリだけが同じ別の呼出元を区別する。PDF のデコーダー，推論ワーカー，取消の範囲をまとめて保持する。書き込み先のパイプが埋まった場合も取消を確認した。

[中断試験](../../tests/fixtures/interruption.rs)は一時領域で同じ試験を子プロセスとして起動し，指定した工程で終了コード 76 を返す。その工程に届かなかった異常終了は不合格。親プロセスが保存先を開き直す。Rust の終了時処理を実行しないため，通常のエラー伝播では検出できない不整合を確認できる。電源断やストレージ自体の破損は再現していない。

| 中断箇所 | 再開時に保証する内容 |
| --- | --- |
| [取込と索引](../../crates/reference-storage/tests/transfer.rs) | 確定した行を維持し，別接続の登録も考慮して重複を再判定する。索引への反映は未処理分だけを再開する |
| [添付](../../crates/reference-storage/src/attachments/staging_tests.rs) | 2 件目のコピー中に中断しても 1 件目の登録と検証記録を維持する。既存の管理コピーを再利用したときも記録し，外部リンクを管理コピーとして扱わない |
| [復元](../../crates/reference-storage/tests/backup_v2.rs) | スナップショット作成後に救出元の PDF が入れ替われば，再確認を求める |
| [プロジェクト](../../crates/reference-runtime/src/services/publishing/projects/tests.rs) | 書誌を置換した後に台帳の確定だけが残っても，書誌を再出力せずに所属を復旧する |
| [設定](../../crates/reference-runtime/src/config/tests.rs) | 設定ファイルの組を旧版または承認した更新後の状態に揃える。外部からの変更を上書きしない |

### PDF 削除時の競合

管理コピー 1 MiB について，削除の承認前と確定後の消去前に各 1 回ハッシュを検査する。別接続からのタグ変更も同時に試した。Linux，debug，5 回ずつ 2 セット。10 回の中央値は 1 回目の書込ロック 48.970 ms，2 回目 93.813 ms，タグ操作 165.685 ms。タグ操作の範囲は 85.159〜623.190 ms。並行ビルドがあったため診断値として扱う。2 回の検査にはそれぞれ目的があり，1 回目の結果を再利用すると，直後に置換された PDF を誤って消去するおそれがある。回帰判定は時間に依存させず，検査回数と変更の成否を確認する。

```sh
cargo nextest run -p reference-storage --stress-count 5 --success-output immediate managed_retirement_measures
```

## v0.13.4　書誌の自動更新と画面

[更新処理](../../crates/reference-runtime/src/services/operations/updates.rs)は起動時に照合し，変更通知をまとめ，各出力先の成否を別々に返す。文献保存を先に終え，[最後の通知まで処理してから終了](../../crates/reference-runtime/tests/closing.rs)する。書誌を置換した後の台帳更新失敗は `TrackingPending` として区別する。この場合の復旧対象は台帳で，出力自体は成功している。

[保存先の選択中](../../crates/scrinium-bib/src/ui/word_panel/export.rs)に比較が切り替わる，画面が閉じる，入力変換が始まる場合を状態別に検査する。変換状態の試験は IME が変換中であるという入力を与える。実際の日本語 IME や OS ごとの保存ダイアログを操作した結果とは区別する。

## v0.13.5　性能と継続的な検査

[性能測定ガイド](../performance-ja.md)と[仕様](performance-qa-ja.md)に従い，公開 main とローカルの結果を分ける。基準候補は実行ごとの中央値を系列ごとに 5 回以上集めて作成する。[集計プログラム](../../tests/performance/collect.py)は基準ファイルを更新しない。

### 公開 main の初回測定

[standard 53132231452](https://github.com/hkrkizum/scrinium-bib/actions/runs/53132231452) は 2027 年 1 月 1 日，`60c0f3c` で 28 分 53 秒。Ubuntu 24.04，AMD EPYC 7763，イメージ `20261129.29.1`。ケースは合格 8，警告 2，失敗・未実施 0。操作を 16 回繰り返した 6 ケースすべてで，終了猶予後の専用ワーカーと残存購読はともに 0 だった。

| 項目 | 中央値 | p95 | 標本数 |
| --- | ---: | ---: | ---: |
| Q01，10 万件，先頭ページ | 0.464 ms | 0.490 ms | 30 |
| Q01，10 万件，`page_sparse` | 1.657 ms | 1.745 ms | 30 |
| Q01，10 万件，`page_phq` | 9.925 ms | 10.069 ms | 30 |

上表は CLI の定常値。初回はそれぞれ 0.869，2.205，10.123 ms。画面操作を含む Q02 の検索は `Elm` 210.9 ms，`Waterfall` 280.35 ms だった。

- M01-docx は閉じた後の匿名常駐メモリが 3 区間で 108.94 → 115.76 → 115.87 MiB。後半の増加は 0.11 MiB だが，定義に従い警告とする。
- M02 は 80.69 → 81.92 → 84.33 MiB。メモリを保持する主体はこの測定から判定できない。
- 上記 2 ケースを初回の基準候補から除外した。1 回で速度の回帰やリークは判断しない。
