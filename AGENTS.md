# Repository Guidelines

## 憲法（Constitution）

作業開始前に必ず参照し、以下の原則を遵守すること：

1. **テスト駆動開発（TDD）** — すべての実装は Red-Green-Refactor の順で進め，失敗するテストまたは実証可能な仕様が存在しない状態で本実装を始めてはならない。
2. **SOLID原則** — 単一責任、拡張可能な設計
3. **YAGNI** — 必要な機能のみ実装
4. **DRY** — 重複排除（ただし3回未満の重複は許容）
5. **ドメイン駆動開発** — ドメインは他のレイヤーから依存しない
6. **Safe Rust** — 本体，ドメイン，IPC，テストを含む全クレートで原則 `unsafe_code = "forbid"` とする。例外は次節の FFI 境界に限る。例外を含めて `unwrap()`，`expect()`，`panic!()`，`unreachable!()` は禁止する。失敗は `Result` 等で伝播し，意図的に無視する場合は理由をコメントに残す。公開 API には `///` ドキュメントコメントを付ける。

## Word 連携と FFI 境界

- Word 執筆では保存済み DOCX を安全な Rust で処理する。Windows 版 Word のリアルタイム連携用に Rust 製 COM アドインの実験を保持する。独立した `crates/reference-word-ffi` だけを `unsafe_code = "deny"` とし，`src/lib.rs` の `mod abi;` に限って `#[allow(unsafe_code)]` を許す。
- `unsafe` は同クレートの `src/abi/` にある DLL 公開関数と外部 ABI 呼び出し，ポインターや戻り値の変換，所有権の管理に限定する。登録方針，文書の判定，引用整形，検索，通信，画面は安全な API で実装する。
- `unsafe_op_in_unsafe_fn`，Clippy の `undocumented_unsafe_blocks` と `missing_safety_doc` を deny とする。各操作の直前に `// SAFETY:` で成立条件と根拠を書く。公開する unsafe 関数には `# Safety` を記す。呼び出し元に生ポインターを持ち出さない。
- COM オブジェクトは取得した STA 上で使い，同じ STA で解放する。`Send` と `Sync` の手動 unsafe 実装を禁止する。DLL 境界で失敗を HRESULT に変換し，巻き戻しを外へ出さない。
- 境界変更時は `mise run lint:rust-policy` と Windows 対象の Clippy，異常系と解放の試験を行う。例外を拡大して検査を回避しない。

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
  - 基本的には`mise run QA`でformat, lint, testをすべて実行する
  - ドキュメント等の編集のみであれば`mise run QA-check`のみでもよい
  - 大幅な変更時には`mise run QA-full`でE2Eテストも含めて実行すること
