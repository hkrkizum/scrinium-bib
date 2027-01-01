# Repository Guidelines

## 憲法（Constitution）

作業開始前に必ず参照し、以下の原則を遵守すること：

1. **テスト駆動開発（TDD）** — すべての実装は Red-Green-Refactor の順で進め，失敗するテストまたは実証可能な仕様が存在しない状態で本実装を始めてはならない。
2. **SOLID原則** — 単一責任、拡張可能な設計
3. **YAGNI** — 必要な機能のみ実装
4. **DRY** — 重複排除（ただし3回未満の重複は許容）
5. **ドメイン駆動開発** — ドメインからサービスや画面へ依存しない。デスクトップの `scrinium_model` は共通の `reference-domain` だけに依存する。[設計と依存方向](docs/architecture-ja.md)に従い，全 Rust ファイルをルートの `mille.toml` に，さらに各クレートの `src/` 内のファイルをクレート直下の `mille.toml` に，それぞれ 1 層ずつ割り当てる。
6. **Safe Rust** — 本体，ドメイン，テストを含む自前の全クレートで `unsafe_code = "forbid"` とする。`unwrap()`，`expect()`，`panic!()`，`unreachable!()` は禁止する。失敗は `Result` 等で伝播し，意図的に無視する場合は理由をコメントに残す。公開 API には `///` ドキュメントコメントを付ける。

## 新しい操作を追加するとき

- 先に画面を作らずに操作できるサービス API と回帰試験を用意する。入力の制約，優先順，競合時の判断はドメインで検査する。サービスは規則と入出力を組み合わせ，結果を値で返す。
- 保存や取込解析の契約は `reference-application` に置く。保存先を差し替えられる操作と，検索・コピー・研究などで受け渡す型は `reference-services` に置き，[公開 API の試験](crates/reference-services/tests/public.rs)で確認する。
- 端末の設定，SQLite，HTTP，描画や推論のプロセスは `reference-runtime` で組み合わせる。推論の応答検証とネイティブの計算は `reference-inference` で扱う。いずれも GPUI に依存させない。[依存先の差し替え方法](docs/internal/plans/injection-75-ja.md)を参照する。
- GUI は選択，入力，ダイアログ，表示，フォーカス，画面の寿命を扱う。画面のコールバックで永続化，外部取得，索引更新，業務上の再試行を組み立てない。コミット後の処理は，元の画面を閉じても完了させる。
- [依存方向](docs/architecture-ja.md)を確認する。モジュールの追加時には Mille の許可範囲と cargo-bylaw の検査対象も確認する。検査のためだけに共有層への例外を広げない。
- 性能の比較には[共通の試験](docs/internal/plans/performance-qa-ja.md)を使う。新しい計測は再現できる入力，正しさの判定，対象とする資源の所有者を明記する。

## Word・LibreOffice Writer 原稿の取り扱い

- 保存済みの DOCX・ODT を安全な Rust で読み取り，元の原稿を変更せずに別名で書き出す。アドインや拡張機能の登録，Word や Writer の起動を前提にしない。
- DOCX では旧版の引用フィールドと文献識別情報の読込互換性を維持する。ODT では旧 Writer 拡張の参照マークを検出したら整形を中止する。
- 原稿処理の変更時は [原稿ファイルの検証手順](docs/development-ja.md#原稿ファイルを検証する) に沿って，`cargo nextest run --locked -p reference-word-docx`，`mise run test:docx`，`mise run library:e2e` で確認する。

## 開発環境

- Nix flakeによって宣言的に環境を定義する。
- miseをタスクランナーとして使用する。
- デフォルトのシェルはNushellとし，レポジトリ内でシェルスクリプトを使用したい場合はnuシェルスクリプトとする。
- 各言語に関するlint，formatterを導入する。

## コミュニケーション規約

- ユーザーとエージェントは日本語で会話すること。「，」「。」を使用すること。
- エージェント間は英語でコミュニケーションしコンテクストを圧縮すること。
- 文書類は日本語での出力とする。
- コード，コードコメント，ターミナルに出力されるメッセージ類はすべて半角英数字とする。
  - ただし，外部提供の `yomiyasu` スキルに付属する linter が出力する日本語メッセージは例外として認める。

## 実装方針・品質保証

- 作業完了時，`mise.toml`に定義されたQAタスクを実行すること
  - `mise run QA` でフォーマットとリントを検査する。ドキュメントのみの変更ではこの検査でよい。
  - 実装を変更した場合は `mise run test` で本体のテストも実行する。ローカルのサービスや推論の変更は `mise run runtime:check`，デスクトップ版の変更は `mise run library:check` で検査する。
  - 大幅な変更時には [CI と同じ検査](docs/development-ja.md#変更を提出する) を実行する。デスクトップ用シェルで `mise run QA-full`，`mise run compare:check`，`mise run library:check`，`mise run library:e2e` を順に実行すること。`QA-full` は `architecture:check` と `runtime:check` を含む。

## パフォーマンス測定と回帰判定

- [手順と判定方法](docs/performance-ja.md)と[測定仕様](docs/internal/plans/performance-qa-ja.md)を参照する。最初に正しい件数，順序，出力，資源の解放を検査する。計測中は他のビルドや性能試験を止め，同じビルド設定，入力，seed，反復回数，表示環境で比較する。
- 画面変更は `mise run perf:quick`，検索・研究・画面の寿命は `mise run perf:standard`，原稿の同時利用は `mise run perf:manuscripts` を使う。復旧，10 万件の負荷，長時間の推移は `mise run perf:weekly` で調べる。実モデルの疎通は `mise run library:verify-model` で別に確認する。
- GitHub Actions の Performance から実行 URL，コミット，`PERF_RESULT` の条件，中央値，p95，件数，未実施項目を残す。公開 main の定期実行で，同一条件かつ同じ CPU 型番の正常な結果が 5 回以上揃ったら，`python3 -B tests/performance/collect.py` に実行 ID を渡して候補を作る。[baselines.json](tests/performance/baselines.json) は出典を確認し，基準値用の別 PR でレビューする。開発ブランチや手元の単発測定を混ぜず，基準を自動更新しない。
- 短縮試験，欠測，`not_comparable` を速度やメモリの合格根拠にしない。ウォームアップ後の常駐量，使用中のヒープ，子プロセス，購読，キャッシュを区別する。負荷をかけた処理と待機対照の両方を記録してからリークの有無を判断する。
