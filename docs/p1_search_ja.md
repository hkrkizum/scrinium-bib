# P1 文献検索の試験記録

[初回の実装計画](initial_implementation_plan_ja.md)の手順 3・4 を画面なしで検証した。[合成文献 A～C](../tests/fixtures/references.json)の表題を検索すると，`うつ` は A だけに，`κ`，`PHQ-9`，`HAM-D` はそれぞれ B だけに一致した。

## 検索方法

[登録に使ったライブラリ](p1_registration_ja.md)の `Library::search` に[検索条件と取得範囲](../crates/reference-application/src/search.rs)を渡す。次の例では，表題に `phq-9` を含む文献を出版年の新しい順に最大 50 件取得する。

```rust
use reference_application::{SearchFilter, SearchRequest, SearchSort};

let page = library.search(SearchRequest {
    filter: SearchFilter::TitleContains("phq-9"),
    sort: SearchSort::YearDescending,
    offset: 0,
    limit: 50,
    generation: 1,
})?;
```

| 検索条件 | 照合方法 |
| --- | --- |
| `SearchFilter::TitleContains("phq-9")` | 英字の大小と全角・半角を区別せず，部分一致で検索して原題を返す。空文字列で全件を表示する |
| `SearchFilter::CitationKey("study2024b")` | 大小文字や末尾の空白も含めて完全一致で照合する |

並べ替えは登録順，原題のバイナリ順，出版年の降順から選べる。同順位は内部 ID の昇順とし，年不明は出版年順の末尾に置く。`records` は指定範囲の文献，`total` は範囲を適用する前の総件数を表す。両方を同じトランザクションで取得する。

非同期で呼び出す場合は毎回異なる `generation` を割り当て，送信前に `SearchResults::begin`，受信時に `accept` を呼ぶ。`current` からは最新の要求に対応するページだけを取得できる。

## 索引と保存データ

[SQLite の検索処理](../crates/reference-storage/src/search.rs)は，接続ごとに初回の表題検索で一時索引を作る。表題と検索語を Unicode NFKC で正規化し，小文字に変換する。正規化後に 3 文字以上ある語は FTS5 の trigram で候補を絞り，文字列の連続を確認する。1～2 文字の語とヌル文字を含む語は正規化した列を直接照合する。

第 1 版・第 2 版の保存ファイルは，[ごみ箱の追加に伴う移行](p1_trash_ja.md)で第 3 版になる。同じ接続で登録した文献は，次の表題検索で索引内の最大 ID を超える分を追加する。[書誌編集](p1_edit_ja.md)で索引にある表題を変更した場合は，書誌と同じトランザクションで該当行を更新する。

ごみ箱の文献も表題索引に残す。`Library::search` と `Library::browse` は通常の文献だけを，`Library::browse_trash` はごみ箱の文献だけを対象にしてから，総件数と表示範囲を求める。完全削除時は同じトランザクションで対象の索引行も削除する。

別の接続からの書き込みは `PRAGMA main.data_version` で検出し，次の空でない表題検索で索引全体を作り直す。接続を閉じると索引は消える。`Library::rebuild_search_index` を呼ぶと接続中でも原題から作り直せる。

## 試験結果

共通の実行環境は Debian 13 x86_64，Rust 1.100.1，rusqlite 0.44.0，同梱の SQLite 3.55.0。試験ごとに空の一時ディレクトリを用意した。試験 ID は[結合テスト](../crates/reference-storage/tests/search.rs)の関数名に対応する。

```sh
cargo test --locked -p reference-storage --test search
mise run check
```

| 要件 ID | 試験 ID | 操作と期待値 | 実測値 | 判定 |
| --- | --- | --- | --- | --- |
| FIND-01，AT-03 の一部 | `short_and_punctuated_titles_match_only_the_expected_work` | 短語，記号，大小・全半角の異なる語で検索し，原題を照合する | 6 通りとも該当する 1 件だけが一致し，原題を保持 | 合格 |
| FIND-01 | `citation_keys_match_exactly_and_never_as_title_terms` | キー全体を指定した場合だけ B を返す | 完全一致は 1 件，接頭辞や大文字違いなどは 0 件 | 合格 |
| FIND-01 | `normalize_both_sides_but_keep_fts_and_sql_syntax_literal` | 全角英字と半角カナを含む文献を追加し，記号も文字として照合する | 引用符や記号を含む 7 例が一致し，演算子に見える 6 例は 0 件 | 合格 |
| FIND-01 | `a_literal_substring_cannot_skip_an_embedded_nul` | ヌル文字を飛ばした語が一致しないことを確かめる | 飛ばすと 0 件，含めると 1 件 | 合格 |
| FIND-01，FIND-02 | `searches_see_committed_registrations_from_both_connections_and_after_reopen` | 2 接続から順に登録し，新しい検索に反映する | 総件数は 0，1，2 件と変化し，再接続後も 2 件 | 合格 |
| FIND-02 | `paging_counts_works_before_joining_authors_and_keeps_total_out_of_range` | 複数著者の文献を 1 件ずつ取得する | 著者順を保持し，範囲外でも総件数は 2 件 | 合格 |
| FIND-02 | `sorting_uses_library_id_to_break_ties_and_places_unknown_years_last` | 年と原題で並べ替え，同順位を照合する | 同年・同題は ID 順，年不明は出版年順の末尾 | 合格 |
| FIND-02 | `rebuilding_and_reopening_keep_the_same_short_and_long_matches` | 索引の再構築と再接続の前後で結果を照合する | 短語・長語とも結果が一致し，保存ファイルの全バイトも一致 | 合格 |
| FIND-02，UI-01 の一部 | `out_of_order_responses_cannot_overwrite_the_latest_search` | 最新の応答の前後に古い応答を渡す | 古い結果を両方とも破棄し，最新の B だけを保持 | 合格 |

## 残課題

今後は著者，掲載誌，年，DOI，PMID，抄録，タグにも検索対象を広げる。Windows 実機の画面操作と，10 万件での索引作成・再構築時間や検索速度の測定は未実施。
