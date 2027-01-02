# 品質検査の選び方

変更中は対象を絞り，提出前には差分全体を検査します。[開発環境](development-ja.md)のデスクトップ用シェルで，最初に `mise run qa:plan` を実行してください。必要な検査と実行環境を一覧にします。比較元と対象のコミットを末尾に指定すると，判定理由も表示します。

## ローカルでの実行

```nu
mise run qa:plan origin/main HEAD
mise run qa:fast
mise run qa:full
```

上の3行はそれぞれ単独で使えます。Full は Fast を1回含みます。Full の前に Fast を手動で済ませる必要はありません。従来の `QA` は `qa:fast`，`QA-full` と `QA-ci` は `qa:full` の別名です。コミット時のフックは Fast を実行します。プッシュ用のフックは不要です。

実行ファイルを使うローカル QA では，`CARGO_BUILD_TARGET` を未設定にするか，`rustc --print host-tuple` と同じ値にします。明示した場合は Cargo の出力先の下にあるターゲット別のディレクトリを参照します。以前のビルドが別のディレクトリに残っていても代用しません。

- **Fast** は書式，コアの Clippy，Mille，安全規約，文書と見本，配置と依存，CI と QA 自体の試験を行います。GUI や外部モデルを起動しません。
- **Full** は環境確認，Fast，`qa:test`，`qa:audit`，`qa:e2e`，`perf:quick`，`perf:manuscripts` の順です。各グループは個別にも実行できます。デスクトップの試験だけなら `mise run qa:test:desktop` を使います。
- **外部資産** は `mise run qa:external` で公開元から [Quarto と RTen のモデル，トークナイザー](../qa/external.toml)を取得します。アーカイブとファイルの SHA-256 を毎回照合します。ネットワークが必要です。
- **配布** は CI が Linux で両 OS 向けにビルドし，Ubuntu 2版と Windows で実物を検証します。CI の Full 合格にはローカル共通検査，外部資産，配布のすべてが必要です。
- **長時間測定** は [Performance](performance-ja.md) の別枠です。`perf:standard` と `perf:weekly` を定期実行し，原因調査には `perf:diagnose`，結果の確認には `perf:report` を使います。測定版と CPU が異なる結果を混ぜません。

## Rust の行カバレッジ

[README のバッジ](../README.md)には，Linux で最後に成功した main の測定値と UTC の日付を表示します。初回の測定までは準備中です。[クレート別の結果](https://github.com/hkrkizum/scrinium-bib/blob/coverage/summary.md)から，測定したコミット，実行した試験，ファイル別の行数を確認できます。

[専用ワークフロー](../.github/workflows/coverage.yml)は毎週木曜 03:47（日本時間）に実行します。[Rust coverage](https://github.com/hkrkizum/scrinium-bib/actions/workflows/coverage.yml) から手動でも実行できます。開発ブランチでの測定は Actions の実行概要と30日間保持する成果物で確認します。計測ジョブは読取専用です。main の先頭コミットの成功時だけ，公開ジョブが独立した `coverage` ブランチの `coverage.svg`，`summary.md`，`report.json` を更新します。失敗時は前回の成功日と数値を残します。

- **対象**　製品と CLI の13パッケージです。コアとデスクトップの nextest で検出した試験を JUnit と照合し，LLVM で結果を統合します。GUI 操作，Windows 配布，実モデルの試験は別途確認します。
- **集計方法**　測定版2では，LLVM が記録したソースの行番号をファイルごとに一度ずつ数え，実行回数が正の行数を対象行数で割ります。インラインテストも実行し，試験専用の行を分子・分母から除きます。テスト専用ファイル，結合テストのソース，QA ツール，比較実験，依存先とビルド生成物は対象外です。旧版とは行の数え方も異なります。[比較結果と除外規則](internal/research/coverage-engines-84-ja.md)を参照してください。
- **未実行行の確認**　Actions の実行画面で `rust-lines-*` をダウンロードし，展開した `index.html` でパッケージを開きます。行番号を選択すると，測定したコミットの該当箇所を GitHub で確認できます。`report.json` にも各ファイルの未実行行番号を `missed` として収録します。
- **手元での再現**　Linux x86_64 のデスクトップ用 Nix シェルで `mise run coverage:rust` を実行します。初回は Rust 公式の LLVM ツールを取得し，固定した SHA-256 と毎回照合します。ビルド用の一時領域に空きが必要です。実行ごとに別の出力先を作り，結果は `target/coverage/report-*/` に残します。依存方向を検査する `lint:coverage` は別のタスクです。
- **生成試験**　通常の QA は既定でシード83，1つの生成試験につき256ケースを使います。[規則ごとの試験方針](internal/research/domain-properties-83-ja.md)も確認してください。定期測定では `PROPTEST_CASES=512`，`PROPTEST_RNG_SEED` は Actions の実行 ID です。再現するには同じコミットで，実行概要に記録した件数とシードを両方指定してください。
- **保守**　Rust の版を上げるときは [計測ツール](../scripts/qa/coverage.nu)の版，配布日，アーカイブの SHA-256 も [rust-overlay](../flake.lock) の固定版と照合して更新します。集計対象や除外規則を変更する場合は [集計結果](../scripts/qa/coverage-report.nu)の `schema` も上げ，異なる条件での比較を避けます。

## 差分の扱い

| 差分・イベント | 範囲 |
| --- | --- |
| ルートの README.md と AGENTS.md，docs 以下の Markdown，指定画像だけ | Fast |
| 規約内の文書の移動や削除 | Fast。リンクが残れば失敗 |
| 見本，実験，検査，実装，設定，権限やファイル種別の変更，領域をまたぐ移動 | Full |
| 差分が空，履歴不足，判定に失敗，手動実行，マージキュー，タグの再構築 | Full |

文書として認めるパスと拡張子は[ポリシー](../qa/policy.toml)で管理します。対象は通常ファイルだけです。画像は `docs/images/` と `docs/internal/images/` に置きます。実行コード，JSON，QMD は文書領域に置けません。文書がなくても製品が作れることを確認するには `mise run qa:without-docs` を使います。ローカルの配置検査は Git のステージ内容，CI は検査対象のコミットを読みます。

`mise run PR` は一時作業ツリーで共通祖先からの差分を判定します。CI は PR のマージ結果，main は push 前後のツリーを比較します。判定は独立です。いずれも同名の **QA complete** が実行結果を集約します。タグで再利用できるのは同じコミット，検査の版，ポリシーに対する main の Full 成功と検証済みの両配布物です。Fast や期限切れなら再構築し，来歴やハッシュが合わない場合は公開しません。

## 検査一覧

`fast` と `full` を合わせたものがローカル Full です。CI はさらに `external` と `package` を実行します。下表の順序と ID は [検査台帳](../qa/policy.toml)と照合します。

| 区分 | 検査 ID | 実行環境 | 確認する内容 |
| --- | --- | --- | --- |
| full | `qa:setup` | linux | Rust，SQLite FTS5，日本語フォントと表示環境 |
| fast | `format` | linux | 全対象の書式 |
| fast | `clippy:core` | linux | 既定の 11 パッケージの全ターゲット |
| fast | `lint:actions` | linux | GitHub Actions の構文 |
| fast | `lint:dist` | linux | 版同期，ライセンス，配布計画 |
| fast | `lint:nix` | linux | Nix 式 |
| fast | `lint:nu` | linux | `nu-lint check --format compact` の全診断を表示し，警告またはエラーが1件でもあれば失敗します。助言だけなら通ります。 |
| fast | `lint:python` | linux | 実験を含む Ruff |
| fast | `lint:toml` | linux | TOML |
| fast | `lint:yaml` | linux | YAML |
| fast | `lint:rust-policy` | linux | Mille と安全規約 |
| fast | `qa:docs` | linux | リンク，見出し，画像，見本と表記。yomiyasu による校正では `docs/internal/` 以下を除きます。 |
| fast | `qa:repository` | linux | 配置，依存方向と循環 |
| fast | `lint:ci` | linux | CI 判定，版，翻訳と自動化の回帰 |
| fast | `qa:automation:rust` | linux | 画面を開かない QA とドライバーの試験 |
| full | `qa:test:core` | linux | 共通サービス，CLI，永続化，移行，復元，doctest |
| full | `test:PR` | linux | 一時リポジトリと模擬 GitHub |
| full | `product:check` | linux | GUI，推論，実行環境と PDF の全ターゲット，probe の Clippy |
| full | `compare:check` | linux | DOCX，PDF，推論の比較ツール |
| full | `test:experiments` | linux | 実験ごとのオフライン試験とテンプレート |
| full | `qa:without-docs` | linux | 文書を除外した一時ディレクトリで CLI と GUI をビルドし，配布計画を照合 |
| full | `lint:bylaw` | linux | 共通ワークスペース，GUI 内部と比較実験の依存 |
| full | `deny:local` | linux | 既定の 11 件のライセンス，禁止依存と取得元 |
| full | `deny:product` | linux | 配布版の禁止依存，ライセンス，取得元，OS 別の重複 |
| full | `audit` | linux | RustSec，撤回された版 |
| full | `qa:audit:adapters` | linux | GUI 各構成と比較ツールなどの追加監査 |
| full | `e2e:build` | linux | アプリ，試験ドライバーと出力見本 |
| full | `e2e:desktop` | linux | 文献と原稿の2系統 |
| full | `e2e:pandoc` | linux | Pandoc の HTML と DOCX 出力 |
| full | `perf:quick` | linux | L01～L03 を各4回 |
| full | `perf:manuscripts` | linux | 5原稿同時表示と終了後の解放 |
| external | `test:quarto` | linux | 固定版による HTML と DOCX 出力 |
| external | `library:verify-model` | linux | 標準モデルの実推論 |
| package | `dist:linux` | linux | Linux アーカイブと SHA-256 |
| package | `dist:windows` | linux | Windows ZIP，インストーラと SHA-256 |
| package | `linux (22.04)` | ubuntu-22.04 | Ubuntu 22.04 の起動 |
| package | `linux (24.04)` | ubuntu-24.04 | Ubuntu 24.04 の起動 |
| package | `windows` | windows | 起動，PDF，メモリ，導入，再導入と削除 |

## 依存の追加と更新

[15 パッケージ](development-ja.md#本体の構成とテスト)はルートの `Cargo.lock` と `target/` を共有します。画面を使わない既定の 11 件と，デスクトップ側の 4 件に分けて実行します。Full では，すべてのメンバーが一度ずつ nextest の対象になることも確認します。

QA，コア，製品，比較実験の各試験では，実行前に `cargo nextest list` で試験を列挙します。実行後に [照合スクリプト](../scripts/qa/nextest.nu)が，その回の JUnit レポートと一覧をパッケージ，試験対象，試験名ごとに照合します。製品では `#[ignore]` の試験も実行し，ほかの区分では除外します。実行する試験がない対象は照合から外しますが，コマンド全体で実行件数がゼロなら失敗です。

| 検査 | 依存の範囲 | 重複の扱い |
| --- | --- | --- |
| `mise run deny:local` | [既定の 11 件](../deny.toml)。CLI，QA と開発用の依存も含む | 指定した版の `syn` と `miniz_oxide` を除いて禁止 |
| `mise run deny:product` | [配布版](../qa/deny-product.toml)。Linux GNU と Windows GNU の `scrinium-bib` に `library` を指定 | cargo-deny でビルド用の依存まで調べ，配布版の通常依存を OS ごとに再検査 |
| `mise run qa:audit:adapters` | GUI と描画診断の脆弱性・取得元，[独立した比較実験 3 件](../qa/deny-experiments.toml) | 比較実験の重複は警告。製品の例外には加えない |

`mise run qa:audit` でまとめて実行できます。RustSec と撤回済みの版の検査にはネットワークを使います。

製品側で直接指定する通常依存は，クレート間でも OS 間でも同じ版に揃えます。既存の外部ライブラリが異なる版を必要とする場合だけ，[間接依存の一覧](../qa/product-duplicates.toml)に理由と OS 別の全バージョンを記録します。新しい重複，版の変更，解消した重複の記載が残っている場合は検査に失敗します。ビルド専用の依存，手続き型マクロとテスト用の依存はこの一覧には含めません。

1. 失敗した OS と親クレートをログで確認します。たとえば `cargo tree --locked -p scrinium-bib --features library --target x86_64-unknown-linux-gnu -e normal,no-proc-macro -i miniz_oxide@0.8.9` で依存元をたどれます。
2. 指定範囲の統一や依存元の更新で解消できるか確認します。解消時は不要な例外を削除します。
3. 外部の制約が残る場合は，cargo-deny の対象を版単位で限定します。通常依存の重複は一覧と突き合わせ，両方の変更理由をレビューします。`skip-tree` による一括除外は認めません。

## 不合格を調べる

1. ログの `QA start` と `QA passed` を照合し，最後の検査を個別に実行します。フックで失敗した場合は `git diff --cached` でステージしたパスも確認します。
2. 画面試験は `target/e2e/` の実行別ログと失敗画像で，最後の `START` と最初の `FAIL` を確認します。[30件の観測点](../tests/qa/scenarios.toml)は共有 DB の順序を保ちます。既定は文献と原稿を別の HOME，DB，仮想画面で2並列にします。`with-env {SCRINIUM_E2E_JOBS: "1"} { mise run qa:e2e }` で同じ検査を直列にします。失敗後に別方式で合格にする経路はありません。
3. 外部資産で失敗したら，公開元の版とハッシュを確認します。破損したファイルは `target/qa-external/` 内の該当キャッシュだけを除去して取り直します。期待するハッシュを手元のファイルに合わせてはいけません。
4. CI ではチェック ID の欠落・重複，取消，期限超過，必要なジョブのスキップを失敗として扱います。配布の手順は[配布マニュアル](distribution-ja.md)を参照してください。

## 検査を追加する

- 失敗する例を先に固定し，[mise](../mise.toml)の実行タスク，ポリシーの担当，この表，独立した[回帰試験](../tests/qa/test-plan.nu)を同時に更新します。Rust は全 manifest の書式，Clippy，nextest と両階層の Mille，cargo-bylaw を検査します。サービスは [GUI を使わない試験](../crates/reference-services/tests/public.rs)も追加します。
- 実行制御は `scripts/` の Nu，固定入力と失敗例は `tests/`，画面観測は [scrinium-e2e](../crates/scrinium-e2e/src/lib.rs)，集計は [scrinium-qa](../crates/scrinium-qa/src/lib.rs) に置きます。どちらも製品から参照できません。通常の nextest では仮想画面を起動しません。
- 読者が使う見本は [examples](../examples/getting-started/forest.bib)，比較研究は[実験一覧](../experiments/README.md)に置きます。実験ごとに入力の取得手順，オフライン試験，必要な外部資産を記し，Python の用途と依存元は[台帳](../qa/python.tsv)に登録します。既存のライセンス生成と任意の ONNX 実装は同等性を確認してから置き換えます。
- 変更の由来は[旧98件の行先](../qa/relocations.tsv)，[文書・見本と実験の行先](../qa/docs-migration-77.tsv)，[旧実行経路](internal/research/qa-inventory-ja.md)，[比較結果](internal/research/qa-parity-ja.md)，[CI の所要時間](internal/research/qa-timing-ja.md)から追跡できます。
