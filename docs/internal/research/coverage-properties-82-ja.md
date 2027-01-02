# 定期カバレッジとプロパティベーステストの採否

[独立レビュー](../reviews/architecture-qa-82-ja.md) · [品質検査の現行手順](../../qa-ja.md) · [現行の性能測定](../../performance-ja.md)

**どちらも採用を推奨する。** 実行されない箇所の発見には行カバレッジ，通った処理が複数の入力でも規則を守るかの確認には生成試験を使う。定期実行と公開は導入案であり，今回の数値はローカルの技術検証である。

## 実測した範囲

v0.13.2 の Linux x86_64，Rust 1.100.1，LLVM 23.1.5 で `reference-domain` の単体・結合テストを実行した。ルートの [lint:coverage](../../../mise.toml) は依存宣言やレイヤー割当の検査で，実行行の測定は行っていない。既存 Nix シェルに cargo-llvm-cov と LLVM の集計コマンドは入っていなかった。検証には Rust 公式の llvm-tools を使い，flake で固定した rust-overlay の対象版のハッシュと照合した。

| 集計 | 結果 |
|---|---:|
| テスト | 10 実行ファイル，62 件成功 |
| 対象 | `crates/reference-domain/src/` の 21 ファイル |
| 行 | **2,603 / 3,148（82.69%）** |
| 関数 | 371 / 468（79.27%） |
| 除外した結合テスト自身 | `tests/` の 9 ファイル，818 行 |

測定用に空の出力先を用意し，`RUSTFLAGS=-C instrument-coverage` とプロセス・モジュールごとに異なる `LLVM_PROFILE_FILE`（`%p-%m.profraw`）を指定した。`cargo nextest run --locked -p reference-domain --no-tests fail` の後，`llvm-profdata merge -sparse` で統合した。10本のテスト実行ファイルを一度ずつ `llvm-cov export -summary-only` に渡し，対象パスの `summary.lines.covered` と `count` を合計した。`llvm-cov report` と一致した。

この数値には `src/` 内のインラインテストも含まれる。逆に，別クレートの試験を通じてしか実行しない行は未実行になる。例えばこの範囲で `identity.rs` は 20 / 47 行，`review.rs` は 37 / 96 行，`selection.rs` は 0 / 14 行だった。呼出側の試験を含む全体計測で再確認してから追加の要否を決める。**この 82.69% を README のアプリ全体の値には使わない。**

## GitHub Actions と README の導入案

以下は試行時の提案。実装した [QA 手順](../../qa-ja.md) では固定した Rust 公式 LLVM ツールで集計し，専用の coverage ブランチに公開する。Pages の有効化権限は不要。生成試験は [ドメイン規則の試験設計](domain-properties-83-ja.md) を参照。

1. **独立した定期ジョブ**　Ubuntu 24.04，週1回と手動実行。例として水曜 18:47 UTC（木曜 03:47 JST）なら現行 Performance の月・木・土曜 18:17 UTC と同じ日を避けられる。通常の PR，リリース，性能測定には追加しない。手動の開発ブランチは確認専用にする。
2. **ツール**　専用の Nix シェルで rust-toolchain.toml と整合する llvm-tools-preview と [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) を固定する。既存の `lint:coverage` と区別し，入口を `mise run coverage:rust` とする。デスクトップ依存の準備を先に行い，計測対象の Cargo 出力，生プロファイル，集計先は実行ごとに分ける。共有の Nix・取得済み依存を使い，通常ビルドのキャッシュへ計測版を書き戻さない。
3. **測定範囲**　ルートの 15 件から scrinium-qa と scrinium-e2e を除く製品・CLI の 13 件を対象とする。比較用3件は元から別管理。コアと製品で nextest の対象を明示し，両方の計測結果をまとめて1回集計する。標準の除外条件と実行したテスト一覧を残す。外部資料が必要な手動試験や長時間計測を一律で有効にしない。GUI 操作 E2E の子プロセスは環境変数を制限しており，通常は計測情報を引き継がない。Windows・実モデル・GUI 操作の網羅率は別指標にする。
4. **分母と比較**　ソースファイルを正規化したパスで1回だけ集計し，対象クレートの `src/` に限定する。外部依存，自動生成物，ビルドスクリプト，結合テストのソース，明示的なテスト専用モジュールは除外する。対象版の 556 ファイル中 196 ファイルに `#[test]` がある。混在ファイルを丸ごと除外せず，当初はインラインテストを含む旨を示す。後日，除外規則を変える場合は測定版も変更する。率は全対象の実行行合計 ÷ 計測可能行合計。クレート別の率の単純平均は使わない。
5. **公開条件**　必須クレートの欠落，テスト失敗，空の分母，プロファイル欠落，範囲外の値では公開しない。SHA，実行日時，分子・分母，クレート別の未実行箇所，ツール版，除外規則，実行 URL を Summary と成果物に残す。異なる SHA の結果や過去の生データを合算しない。最初の数回は推移を観察し，一律の合格率は課さない。
6. **README 表示**　最初の全対象計測に成功後，例として `Rust 行カバレッジ（Linux） NN.N% · YYYY-MM-DD` と読める静的 SVG を貼り，詳細レポートへリンクする。失敗時は最終成功日を残す。GitHub の通常のワークフロー状態バッジは成否だけを示す。期限付き成果物の URL は画像の参照先にしない。
7. **公開先**　第一候補は [GitHub Pages](https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages)。確認時の `gh api repos/hkrkizum/scrinium-bib` は `visibility=public`，`has_pages=false`，既定ブランチは main。導入時は再確認し，既存サイトを置き換えずに GitHub Actions から公開する設定を行う。別の公開ジョブだけに `pages: write` と `id-token: write` を与え，対象リポジトリの main の成功した測定に限定する。Pages を使わない場合は，専用ブランチで SVG と集計 JSON のみを更新する方法を比較する。保護された main に定期コミットは不要。外部サービスへソースを送信する必要もない。

## プロパティベーステストの試行

対象版の Rust で，単一の期待値に依存せず，入力集合を変えても守る性質を検証した。試行は作業ツリー外で実施し，プロダクトに依存追加は行っていない。

| 入力と性質 | 結果 | 常設する試験 |
|---|---|---|
| [取込候補](../../../crates/reference-application/src/transfer/matching.rs)で，同じ候補集合の順列に対し判定が一定 | 実際の SQLite と RIS で，ごみ箱の候補を先に登録すると Trashed，逆では Ambiguous | 取込履歴なしの 1〜3 件を偽の Catalog で列挙し，状態・許可操作・照合済み属性を比較。実 DB の2件の反例も残す |
| [正規化](../../../crates/reference-application/src/identifiers.rs)で `normalize(normalize(x)) == normalize(x)` | ASCII 大文字 26 種と U+0300〜U+036F の結合記号 112 種の直積で 6 / 2,912 件が不一致 | 最小反例と同値表記の例を固定する。先頭ゼロ，原文，DOI・PMID の区別も従来どおり検査 |
| [引用 ID](../../../crates/reference-domain/src/lib.rs)で RFC 4648 の期待値，復号，非正規な末尾の拒否 | 16 バイトのうち1か所ずつを 0〜255 に変えた 4,096 ケースと各3種類の余剰ビットを変えた 12,288 ケースが合格 | 本体とは別のビット列分割法で期待値を算出する。全バイトを同時に変える生成と既知の Quarto 例を併用 |

正規化の反例は H + U+0331，J + U+030C，T + U+0308，T + U+0344，W + U+030A，Y + U+030A。引用 ID のケース数は入力操作の数で，同じ全ゼロ入力を含む。128 ビット全体の総当たりを意味しない。

### 使い分けと順序

- **先に小さい有限集合を全列挙**。上の3件は追加クレートなしで高速に再現できる。失敗が一つでもあれば，最小反例を具体的な回帰試験として保存する。
- **可変長の組合せには proptest を限定導入する案を推奨**。例えば [重複候補](../../../crates/reference-application/src/duplicates.rs) の順序・重複排除を小さな全ペアの独立実装と比較する。[詳細検索](../../../crates/reference-application/tests/search_grammar.rs) は文法上表現可能な条件を生成して，表示後の再解析結果を比較する。エスケープ，空欄，NOT，OR，処理量の上限を含める。反例を小さくできる点を評価し，任意文字列を単に入力して終了するだけの試験は避ける。
- ルート Cargo.lock に proptest と quickcheck はない。導入時は対象クレートの dev-dependencies に限り，Mille の許可も試験層に絞る。cargo-deny，追加ビルド時間，テスト時間を確認する。通常は固定した少数のケース，週次は異なるシードを多く試し，失敗時にシードと縮小後の入力を残す。nextest の関数数と生成した入力数を混同しない。
- PDF の描画，GPUI の入力，SQLite のロックや原子性，実モデル，OS の配布確認には現在の結合試験や E2E が必要。既知の不具合，独立した実ファイル，負荷上限を確認する試験は残す。
