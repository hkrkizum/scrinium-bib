# QA 移行前の Build 実測

2027 年 1 月 1 日（UTC）の公開リポジトリで，成功した文書限定の PR 2 件と通常の PR 2 件を調べました。すべて第 1 試行です。文書限定の旧検査と移行後の Fast，通常の旧検査と移行後の Full を，それぞれ同じイベントで比較するための記録です。

## 所要時間とランナーの使用量

単位は秒です。実行全体は GitHub Actions API の `created_at` から `updated_at` までで，待ち時間を含みます。ランナー使用量は実行した各ジョブの `started_at` から `completed_at` までを合計しました。並列部分は重複して数え，課金用の丸めや OS による倍率は適用しません。比較対象の SHA は各 PR の `head_sha` です。

| 旧区分と実行 | SHA | 全体 | ランナー合計 | 実行ジョブ数 | checks |
|---|---|---:|---:|---:|---:|
| [docs 53069953185](https://github.com/hkrkizum/scrinium-bib/actions/runs/53069953185) | `38fa9d29b612513b98e1a3dc2642ac5b72f39706f5d7befdc8d1884091dad8ff` | 22 | 16 | 2 | 11 |
| [docs 53073759030](https://github.com/hkrkizum/scrinium-bib/actions/runs/53073759030) | `c2b151c9c82443ed1883a1ea106d91741f833343b7a0a4da5ab3a6f3849cf1cb` | 32 | 26 | 2 | 19 |
| [full 53090044081](https://github.com/hkrkizum/scrinium-bib/actions/runs/53090044081) | `29241398a649259d38b871d1d1544ac4bb618bd67a3a5ec8d6c3a9bd5f21b753` | 820 | 1919 | 7 | 804 |
| [full 53118541540](https://github.com/hkrkizum/scrinium-bib/actions/runs/53118541540) | `db467593c1a37da78019057132f6205fbfe6f9ee858d1134c389559c2b9d707c` | 1338 | 2378 | 7 | 683 |

旧 docs の 2 ジョブは変更判定と文書検査です。リンク・練習用ファイルなどの確認は順に 0 秒と 1 秒，文書の Lint は 7 秒と 11 秒でした。API は秒単位のため，0 秒の工程にも実行記録があります。Nix・Cargo の準備，Mille，コアの Clippy は旧 docs の対象外です。Fast との比較では増えた検査を併記します。

## 通常の PR の内訳

両方とも変更判定は 9 秒です。次の表は各ステップまたはジョブの実測で，単位は秒です。配布物は両 OS 向けに並列で作ります。

| 項目 | 53090044081 | 53118541540 |
|---|---:|---:|
| checks の開発環境準備 | 133 | 132 |
| 書式，静的検査，試験，依存規則，設計検査 | 240 | 207 |
| 比較ツールの検査 | 49 | 39 |
| Pandoc・日本語フォントの導入 | 28 | 14 |
| Quarto の描画 | 8 | 6 |
| デスクトップのビルドと試験 | 175 | 75 |
| 仮想画面での E2E | 164 | 160 |
| 短時間の開閉試験 | 対象外 | 45 |
| Windows 配布物作成ジョブ | 524 | 306 |
| Linux 配布物作成ジョブ | 439 | 1251 |
| Windows 配布検証ジョブ | 73 | 70 |
| Ubuntu 22.04 配布検証ジョブ | 35 | 24 |
| Ubuntu 24.04 配布検証ジョブ | 35 | 35 |

53118541540 では配布物のビルド，展開，検証のステップが Windows で 200 秒，Linux で 1152 秒でした。後者のジョブが全体の完了を遅らせています。短時間試験では L01，L02，L03 の 3 件を記録しました。旧ステップの件数から新しい台帳の検査 ID 数は推定できません。

## キャッシュの条件

各ジョブのログで，復元を始める直前の `Cache hit for` または `Cache hit for restore-key` から `Cache restored successfully` までを測り，0.1 秒に丸めました。Nix の事前照会は除きました。次の値は上記の準備時間に含まれます。

| 実行 | ジョブ | Nix 完全一致 | Cargo の状態と復元時間 |
|---|---|---:|---|
| 53090044081 | checks | 39.4 秒 | 部分一致 69.0 秒 |
| 53090044081 | Windows 配布 | 31.5 秒 | 部分一致 29.0 秒 |
| 53090044081 | Linux 配布 | 41.9 秒 | 部分一致 40.9 秒 |
| 53118541540 | checks | 33.1 秒 | 部分一致 75.7 秒 |
| 53118541540 | Windows 配布 | 32.5 秒 | 完全一致 35.6 秒 |
| 53118541540 | Linux 配布 | 44.4 秒 | 該当なし |

参考として，[移行前の手動実行 53142154097](https://github.com/hkrkizum/scrinium-bib/actions/runs/53142154097) の SHA は `35aaa484c485f495f4a457409ce6ba6149d8852da7d647a171bb43a4f0b7f261` です。配布を省いた 2 ジョブで全体 1476 秒，ランナー合計 1470 秒，Nix の復元 26.7 秒，Cargo の復元なし，デスクトップのビルドと試験 415 秒，E2E 173 秒でした。対象範囲が異なるため，通常 PR の比較から外しました。

## 再確認する方法

GitHub CLI で各実行と試行別のジョブ一覧を読み，ステップの開始・終了とログを照合します。古いログには保存期限があります。

```nu
let id = 53118541540
let repo = 'hkrkizum/scrinium-bib'
gh api $"repos/($repo)/actions/runs/($id)" | from json | select head_sha event created_at updated_at
gh api $"repos/($repo)/actions/runs/($id)/attempts/1/jobs?per_page=100" | from json | get jobs | where conclusion == success | select name started_at completed_at steps
```

移行後は Fast と Full の実行 URL，試行番号，SHA，検査 ID 数，キャッシュの一致状況を先に確かめます。準備，ビルド，E2E，短時間測定，配布の各時間とランナー合計をそろえたうえで，旧区分との差を評価します。上記は移行前の値だけで，移行による短縮量を示すものではありません。
