# パフォーマンス測定と結果の読み方

検査の選び方と失敗時の調べ方は[品質検査の手引き](qa-ja.md)を参照してください。

Scrinium Bib の検索が遅いときや，画面を閉じてもメモリが戻らないときに，どこを確認するかをまとめます。自分の文献を送る必要はありません。公開の測定には合成文献と一時的なライブラリを使います。

## 公開された結果を確認する

[GitHub Actions の Performance](https://github.com/hkrkizum/scrinium-bib/actions/workflows/performance.yml) から対象の実行を開き，Summary でケース別の結果を確認してください。変更前後を比較するときは，ブランチ，コミット，測定条件，試験の種類を合わせます。実行が省略されたケースは合格件数に入りません。

計測版（`measurement_version`）は，従来の Python ドライバーによる v1 と Rust ドライバーによる v2 を分けて記録します。版が違う結果は同じ系列で比較せず，v2 の基準値には v2 の実行だけを使ってください。

| 知りたいこと | 確認する試験 | 着目する点 |
|---|---|---|
| 文献をすぐに探せるか | Q01・Q02 | 初回検索と繰り返し検索を分ける。10 万件のスクロールでは表示する行の正しさも確認する |
| 研究・PDF の処理を繰り返していないか | Q03・Q04 | PDF の再読込，キャッシュの利用，取消後の処理，索引の版を確認する |
| 閉じた画面の処理が残っていないか | L01〜L03・M01・M02 | 購読数，子プロセス，アプリ本体のメモリの推移を確認する |
| 取込の中断や大量の添付に耐えられるか | S01〜S03 | 再開後の件数，復元した PDF，10 万件の 2 種類のデータ分布を確認する |
| 長時間の利用で増え続けるか | T01 | 同じプロセスで待機 15 分，操作 90 分，待機 15 分を比較する |

`pass` は正しさの検査に合格，`warn` は継続したメモリ増加などの要調査，`fail` は誤答や解放されない資源，`error` は準備の失敗や観測の欠落を表します。時間の判定が `not_comparable` のときは基準がないか，条件が一致していません。速度の改善や悪化は断定できません。

画面の計測にはキー入力と表示確認の時間も入ります。中央値は典型的な待ち時間を，p95 は遅い側の応答を示します。30 件未満の p95 は参考値です。

## 準備に時間がかかったとき

Summary の **Dependency cache** で Nix と Cargo の復元状況と所要時間を確認します。Nix の `Hit` はデータを復元した場合です。Cargo の `Exact hit` は完全一致，`Exact miss` は完全一致なしを示します。後者でも `Compiled dependencies restored` とあれば，復元処理の前になかったコンパイル済みファイルが現れています。セットアップのログで `Restored from cache key` または `No cache found` を確認してください。時間にはシェルの準備や依存情報の取得も含まれます。

**Performance builds** は GUI，release の CLI，整形例，テスト用バイナリについて，今回必要なビルドの所要時間を個別に表示します。測定ケースの時間とは別です。Performance は [Build の依存キャッシュ](development-ja.md#キャッシュの再利用)を読み取るだけです。合成データ，索引，測定結果を再利用しません。

## メモリの増加を切り分ける

1. 画面を閉じた後に残った購読や専用ワーカーがないか確認します。推論器には再利用のための待機時間があります。
2. アプリ本体と子プロセスを分け，初回の読込後と繰り返した後を比較します。Linux では本体の匿名常駐メモリ `RssAnon` を使います。Windows のワーキングセットとは別に記録します。
3. 16 回以上の開閉で最初の 4 分の 1 を除き，残りを 3 区間に分けます。中央値の幅が 2 MiB 以内なら安定，それを超えて単調に増えれば要調査です。待機だけでも同様に増えるかを `diagnose` で確認します。
4. 解放後もアロケーターがメモリを保持することがあります。累積割当量，使用中のヒープ，常駐メモリ，生存する資源の数は別々に記録します。短い測定や単発の増加だけでリークとは判断しません。

## 手元で再現する

[開発環境](development-ja.md)の Linux デスクトップ用 Nix シェルで，別のビルドや負荷試験を止めてから実行します。

| 実行コマンド | 用途 |
|---|---|
| `mise run perf:quick` | 設定，研究，PDF を 4 回ずつ開閉して資源の解放を確認 |
| `mise run perf:standard` | 画面ごとの 16 回の開閉，検索，整形，研究，索引を順番に測定 |
| `mise run perf:manuscripts` | 1 つのアプリで 5 つの DOCX の比較画面を同時に開き，内容，終了後のメモリと購読を確認 |
| `mise run perf:weekly` | 障害復旧，高負荷，割当て，120 分試験を実行 |

結果は `target/performance/latest.json` が指すディレクトリの `summary.json` にあります。`perf:manuscripts` の結果は標準出力の JSON で確認してください。表示中の使用量と，すべて閉じて 1 秒後と 5 秒後の値を記録します。単独の比較画面を反復する M01 とは条件が異なります。

通常の推論制御試験は固定した入力を使います。[学習済みモデル](installation-ja.md#学習済みモデルのダウンロード)を使う場合は，`SCRINIUM_TEST_RTEN` に `model.onnx` と `tokenizer.json` のある検証用フォルダー，`SCRINIUM_RTEN_CANDIDATE` に信頼できる実行ファイルの絶対パスを指定し，`mise run library:verify-model` を実行してください。確認できるのはモデルの起動と推論の動作です。検索精度を比較するには共通の評価用文献が必要です。

### 編集と取込のどちらで増えているかを調べる

M02 で警告が出た場合は，デスクトップビルドの実行ファイルを `APP` に設定し，同じビルドで次の試験を順に行います。各コマンドは別のアプリを起動し，32 回反復後に 60 秒待機します。標準の M02 は両操作を順に実行するので，分けた診断結果は基準値に含めません。

```sh
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf desktop "$APP" M02 --cycles 32 --idle 60 --control
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf desktop "$APP" M02-editor --cycles 32 --idle 60
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf desktop "$APP" M02-import --cycles 32 --idle 60
```

`correct` が真であることを確認し，`resources` の残存数，`app_after_each_close_mib` の推移，`after_idle.anon_bytes` を比較します。上から順に無操作，著者欄の開閉と編集取消，取込プレビューの取消です。

## 基準値を収集する

1. 公開本家の `main` で定期実行された Performance を確認します。日本時間の火曜・金曜 03:17 に `standard`，日曜 03:17 に `weekly` を予定しています。同じ条件で公開本家の `main` から手動実行した結果も照合できます。基準値のために手動で繰り返す必要はありません。
2. 測定結果のログで `PERF_RESULT` 行を確認し，対象系列ごとに CPU 型番を含めて同じ条件の正常な実行を 5 回以上選びます。実行 URL 末尾の数値が実行 ID です。再実行は独立した 1 回に数えません。
3. 開発シェルから GitHub CLI で次のコマンドを実行します。`RUN_ID_1` などはそれぞれの実行 ID に置き換えてください。

```sh
# 収集中は系列ごとの採用可能数と不足数を確認できます。
nu --no-config-file scripts/ci/collect-performance.nu --progress RUN_ID_1 RUN_ID_2

# 5 回以上揃った系列の候補を出力します。
nu --no-config-file scripts/ci/collect-performance.nu RUN_ID_1 RUN_ID_2 RUN_ID_3 RUN_ID_4 RUN_ID_5 > candidate.json
```

4. `--progress` は CPU 型番ごとに表示します。異なる型番の実行を含む場合は，候補の生成時に `--cpu 'AMD EPYC 7763 64-Core Processor'` のように出力にある型番を指定してください。実行ごとの出典，ランナーのイメージ，測定条件，中央値も確認します。候補の出力に含まれない既存系列は保持してください。採用する系列だけを [baselines.json](../tests/performance/baselines.json) に反映し，変更理由と実行 URL を基準値用の独立した PR に記録します。ツールは基準を自動更新しません。
5. 既定では各実行の中央値から求めた中央値を基準とし，悪化率が 20% を超え，かつ差が 5 ms を超えたときに警告します。計測方法を変えた場合は計測版を更新し，別の系列として取り直します。

[全ケースの条件と導入時の測定記録](internal/plans/performance-qa-ja.md) ・ [追加の診断コマンド](development-ja.md#性能とリソースの寿命を検査する)
