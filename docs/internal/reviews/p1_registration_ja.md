# P1 文献登録の試験記録

[初回の実装計画](../plans/initial_implementation_plan_ja.md) の P1 手順 1・2 を，画面を使わずに検証した。合成文献 A～C を登録して接続を閉じ，同じ SQLite ファイルを開き直すと，内部 ID，引用キー，書誌，著者順が 3 件とも一致した。

## 使い方と再現手順

[保存先](../../../crates/reference-storage/src/lib.rs)を `SqliteStore::open(path)` で開き，[アプリケーション層](../../../crates/reference-application/src/lib.rs)の `Library::new(store)` に渡す。`register(key, &work)` は登録した文献の内部 ID を返す。`list()` は登録順に文献を返す。

現段階では登録時に引用キーを指定する。英字の大小を区別し，空文字列，空白や制御文字を含むキー，登録済みのキーを拒否する。[ごみ箱](p1_trash_ja.md)の文献と完全削除した文献のキーも使用済みとして扱う。入力した原題と著者名は書き換えない。

[第 4 版](p1_trash_ja.md#第-4-版への移行と復旧)では PMID と抄録を任意で登録できる。どちらも省略する場合は `Bibliography` の `pmid` と `abstract_text` に `None` を指定する。旧版から移行した文献では両項目とも未設定になる。検索方法と試験結果は[文献検索の記録](p1_search_ja.md)にまとめた。

標準の開発シェルで次のコマンドを実行する。各試験で一時ディレクトリを用意する。合成文献を使う試験だけが[共通データ](../../../tests/fixtures/references.json)を読み込む。再度開く際にはデータを投入しない。

```sh
cargo nextest run --locked -p reference-storage --test registration
mise run check
```

## 試験結果

共通の実行環境は Debian 13 x86_64，Rust 1.100.1，rusqlite 0.44.0，同梱の SQLite 3.55.0。表の試験 ID は[結合テスト](../../../crates/reference-storage/tests/registration.rs)の関数名で，証跡となる検査を追跡できる。

| 要件 ID | 試験 ID | 操作と期待値 | 実測値 | 判定 |
| --- | --- | --- | --- | --- |
| LIB-01 | `same_author_and_year_preserve_two_distinct_references` | 同一著者・同一年の A と B を登録し，2 件を区別する | 内部 ID は別々で，両方の原題とキーが一致 | 合格 |
| LIB-01，DATA-01 | `reopen_restores_all_three_fixtures_without_reseeding` | A～C を保存し，開き直して全項目を照合する | 3 件が一致し，C は団体著者の報告書 | 合格 |
| LIB-01 | `reopen_preserves_author_order_and_unknown_year_and_doi` | 英文の文献を保存し，著者順と欠損値を照合する | 個人，団体，個人の順を保持し，年と DOI は未設定 | 合格 |
| LIB-01 | `books_chapters_and_other_works_keep_kind_and_optional_fields` | 書籍，章，その他を保存して開き直す | 3 種別，DOI，空の著者列が一致 | 合格 |
| LIB-01 | `blank_or_broken_citation_keys_are_rejected_without_writing` | 空欄，空白，制御文字を含むキーを拒否する | 5 例とも拒否し，登録は 0 件 | 合格 |
| LIB-01 | `duplicate_key_never_replaces_a_work_or_adds_authors` | 別の接続から A と同じキーで B を登録し，衝突を検出する | A の内容は変わらず，著者は 1 件 | 合格 |
| LIB-01，DATA-03 | `failure_on_second_author_rolls_back_the_entire_registration` | 2 番目の著者で書込みを失敗させ，全体を取り消す | 書誌と著者は各 0 件。同じキーで再登録できた | 合格 |
| DATA-01 | `library_requires_a_persistent_file` | 一時的な保存先を拒否する | 空のパスとメモリ上の 2 形式を拒否 | 合格 |
| DATA-03 | `newer_database_is_rejected_without_modifying_the_file` | 登録済みの DB を未知の版に変え，開く操作を拒否する | 操作前後でファイルの全バイトが一致 | 合格 |
| DATA-03 | `writer_rechecks_schema_version_before_saving` | 接続中に別の接続で版を変更し，登録を拒否する | 追加は 0 件 | 合格 |
| DATA-03 | `unrelated_unversioned_database_is_untouched` | 別用途の DB を初期化しない | ファイルの全バイトが一致 | 合格 |
| DATA-03 | `same_version_number_does_not_make_another_database_a_library` | 版番号が同じ別用途の DB を拒否する | 接続時に拒否 | 合格 |
| FIND-01 の前提 | `bundled_sqlite_supports_fts5_trigrams_for_original_titles` | 一時索引で A の原題の先頭 3 文字を検索する | A のみ 1 件 | 合格 |

## 残課題

- LIB-01 の[書誌編集](p1_edit_ja.md)は登録後の試験にまとめた。引用キーの自動提案，月日や巻号頁などの追加項目は未実装。
- DATA-01・03 は SQLite ファイル単位の試験に限る。[第 1～3 版からの移行と復旧](p1_trash_ja.md#第-4-版への移行と復旧)を検証した。添付を含む復元は[統合試験](library-results-ja.md)で確認した。
- [文献検索](p1_search_ja.md)と[画面からの操作](p1_library_ja.md)は Linux で確認した。Windows 11 x64 での動作確認は未実施。
