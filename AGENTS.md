# Repository Guidelines

## 憲法（Constitution）

作業開始前に必ず参照し、以下の原則を遵守すること：

1. **テスト駆動開発（TDD）** — すべての実装は Red-Green-Refactor の順で進め，失敗するテストまたは実証可能な仕様が存在しない状態で本実装を始めてはならない。
2. **SOLID原則** — 単一責任、拡張可能な設計
3. **YAGNI** — 必要な機能のみ実装
4. **DRY** — 重複排除（ただし3回未満の重複は許容）
5. **ドメイン駆動開発** — ドメインからサービスや画面へ依存しない。デスクトップの `scrinium_model` は共通の `reference-domain` だけに依存する。[設計と依存方向](docs/architecture-ja.md)に従い，全 Rust ファイルをルートの `mille.toml` に，さらに各クレートの `src/` 内のファイルをクレート直下の `mille.toml` に，それぞれ 1 層ずつ割り当てる。
6. **Safe Rust** — 本体，ドメイン，テストを含む自前の全クレートで `unsafe_code = "forbid"` とする。`unwrap()`，`expect()`，`panic!()`，`unreachable!()` は禁止する。失敗は `Result` 等で伝播し，意図的に無視する場合は理由をコメントに残す。公開 API には `///` ドキュメントコメントを付ける。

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
  - 実装を変更した場合は `mise run test` で本体のテストも実行する。デスクトップ版の変更は `mise run library:check` で検査する。
  - 大幅な変更時には [CI と同じ検査](docs/development-ja.md#変更を提出する) を実行する。デスクトップ用シェルで `mise run QA-full`，`mise run compare:check`，`mise run library:check`，`mise run library:e2e` を順に実行すること。`QA-full` は `architecture:check` を含む。
