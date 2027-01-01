# P1 文献検索の試験記録

[初回の実装計画](../plans/initial_implementation_plan_ja.md)の手順 3・4 を画面なしで検証した。[合成文献 A～C](../../../tests/fixtures/references.json)の表題を検索すると，`うつ` は A だけに，`κ`，`PHQ-9`，`HAM-D` はそれぞれ B だけに一致した。

## 画面での検索

[文献管理画面](p1_library_ja.md)で検索欄の左のメニューを開き，「部分一致」または「完全一致」の下から項目を 1 つ選ぶ。検索語を入力し，Enter または「検索」で確定する。検索対象を変えると，入力した語で再検索する。検索語を消すと，選択中のコレクション，タグ，ごみ箱などの範囲を保ったまま全件に戻る。

引用キー以外の項目では英字の大小と全角・半角を区別しない。表示と保存には原文を使う。例えば，抄録に「第１報」と記載した文献は「第1報」で探せる。

| 項目 | 照合方法 | 検索条件の例（`SearchFilter`） |
| --- | --- | --- |
| 表題 | 部分一致。空文字列で絞り込みを解除する | `TitleContains("phq-9")` |
| 著者 | 個人は「姓 名」，団体は団体名の部分一致。複数の著者にはまたがらない | `AuthorContains("山田")` |
| 掲載誌 | 掲載誌・収録書の部分一致 | `ContainerContains("雑誌")` |
| 抄録 | 複数行の本文の部分一致 | `AbstractContains("第1報")` |
| タグ | タグ名の部分一致。コレクション名は対象外 | `TagContains("phq")` |
| 出版年 | 年全体が一致。年不明は除く | `Year("2024")` |
| DOI | 前後の空白と `DOI:` や `https://doi.org/` などの接頭辞を除いて完全一致 | `Doi("10.1234/abc-007")` |
| PMID | 前後の空白を除き，先頭のゼロを含めて完全一致 | `Pmid("00123456")` |
| 引用キー | 大小文字や末尾の空白も含めて完全一致 | `CitationKey("study2024b")` |

## プログラムからの検索

[登録に使ったライブラリ](p1_registration_ja.md)の `Library::search` に[検索条件と取得範囲](../../../crates/reference-application/src/search.rs)を渡す。次の例では，表題に `phq-9` を含む文献を出版年の新しい順に最大 50 件取得する。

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

画面で入力を消したときは，どの項目を選んでいても `SearchFilter::TitleContains("")` を渡す。ほかの項目に直接空文字列を渡すと 0 件になる。

並べ替えは登録順，原題のバイナリ順，出版年の降順から選べる。同順位は内部 ID の昇順とし，年不明は出版年順の末尾に置く。`records` は指定範囲の文献，`total` は範囲を適用する前の総件数を表す。両方を同じトランザクションで取得する。

非同期で呼び出す場合は毎回異なる `generation` を割り当て，送信前に `SearchResults::begin`，受信時に `accept` を呼ぶ。`current` からは最新の要求に対応するページだけを取得できる。

## 索引と保存データ

[第 4 版への移行](p1_trash_ja.md#第-4-版への移行と復旧)で，PMID と抄録の保存先を追加した。どちらも省略できる。旧版から引き継いだ文献は，必要に応じて[書誌編集](p1_edit_ja.md)で追記できる。

[SQLite の検索処理](../../../crates/reference-storage/src/search.rs)は，表題，著者，掲載誌・収録書，抄録，DOI，PMID の検索時に，[永続索引](../../../crates/reference-storage/src/index.rs)を使う。検索対象と検索語を Unicode NFKC で正規化し，小文字に変換する。

正規化後に 3 文字以上ある語は FTS5 の trigram で候補を絞る。候補が 2,048 件を超えると，文献ごとに候補を読み出す費用が増えるため，[一時表](../../../crates/reference-storage/src/search_index.sql)の正規化した列を直接照合する。1～2 文字の語とヌル文字を含む語も直接照合する。いずれの場合も同じ部分一致または完全一致の条件を適用する。

出版年と引用キーは書誌の列を直接照合する。タグは最新の名前と所属から検索する。複数の著者やタグが一致しても，文献 1 件につき 1 行だけを返す。

登録と編集に伴う索引更新は書誌と同じトランザクションで実行する。別の接続からの直接変更もトリガーで対象 ID を記録し，次に索引を使う時点で反映する。接続を閉じても索引は残る。`SqliteStore::verify_search_index` は保存した書誌との照合，FTS5 の検査，必要時の再構築を行う。[複合検索の条件と操作例](../../library-guide-ja.md)も参照。

ごみ箱の文献も索引に残す。`Library::search` と `Library::browse` は通常の文献だけを，`Library::browse_trash` はごみ箱の文献だけを対象にしてから，総件数と表示範囲を求める。完全削除時は同じトランザクションで対象の索引行も削除する。

## 試験結果

共通の実行環境は Debian 13 x86_64，Rust 1.100.1，rusqlite 0.44.0，同梱の SQLite 3.55.0。試験ごとに空の一時ディレクトリを用意した。試験 ID は[結合テスト](../../../crates/reference-storage/tests/search.rs)の関数名に対応する。

```sh
cargo nextest run --locked -p reference-storage --test search
mise run QA-full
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

## 検索項目を増やした後の試験

同じ環境で検索の結合テスト 19 件が合格した。画面側は GPUI 0.3.0，GPUI Kit 1.0.0 のデスクトップ用シェルで `mise run library:check` を実行した。

| 要件 ID | 試験 ID と証跡 | 操作と期待値 | 実測値 | 判定 |
| --- | --- | --- | --- | --- |
| FIND-01 | `search_distinguishes_people_organizations_publications_and_years` | 姓，団体名，掲載誌，年で絞る。著者をまたぐ語や年の一部を除く | 山田は A・B，研究班は C。著者をまたぐ語と 3 桁の年は 0 件 | 合格 |
| FIND-01 | `identifiers_match_whole_values_and_abstracts_match_literal_text` | DOI と PMID の表記を変え，抄録を記号や短語で検索する | URL，接頭辞付き DOI，前後に改行などがある PMID で同じ 1 件。識別子の一部は 0 件。抄録の引用符も照合し原文を保持 | 合格 |
| FIND-01・02 | `tag_search_combines_with_collection_paging_changes_and_trash` | 同名のコレクションとタグを作り，タグを改名してごみ箱へ移す | タグに一致する文献は 2 件，コレクション内は 1 件。改名後の 1 件を移すと通常 0 件，ごみ箱 1 件 | 合格 |
| FIND-02 | `changing_only_metadata_refreshes_each_field_locally_and_on_other_connections` | 表題を変えずに 6 項目を編集し，別の接続と再構築後も照合する | すべての項目で編集後は A だけが一致。元に戻すと 0 件 | 合格 |
| LIB-01，DATA-03 | [FIND-05](../../../crates/reference-storage/tests/registration.rs)，[FIND-06](../../../crates/reference-storage/tests/edit.rs) | 先頭のゼロと改行を保存し，片方を消す。保存失敗と同時編集を試す | 旧版の編集内容による上書きを拒否。保存失敗時に書誌と著者をまとめて復旧 | 合格 |
| FIND-01・02 | [FIND-07](../../../crates/scrinium-bib/src/domain/form.rs)，[FIND-08](../../../crates/reference-runtime/src/services/worker.rs) | 9 項目の切替と解除，分類内とごみ箱での絞り込みを確認する | 検索語を消しても選択中のタグ内は 1 件。移動後の抄録検索はタグ内 0 件，ごみ箱 1 件 | 合格 |

### Linux でのオフライン画面試験

外部ネットワークを遮断し，Xvfb の 1310 × 780 の画面で開発用ビルドを起動した。第 3 版の合成文献 A～C を複製し，A と B にタグ「PHQ-9」，A にコレクション「尺度研究」が付いた状態から始めた。日本語は貼り付けて入力した。

| 要件 ID | 試験 ID | 操作と期待値 | 実測値と証跡 | 判定 |
| --- | --- | --- | --- | --- |
| FIND-01，LIB-01 | GUI-FIND-01 | 著者「山田」で A・B を表示し，B に DOI の URL，PMID，2 行の抄録を保存する | 2 件から B を編集できた。再起動後も `work_details` の PMID は `00123456`，抄録の全角数字と改行も一致 | 合格 |
| FIND-01 | GUI-FIND-02 | 再起動前後に識別子の全体と抄録の一部で B を探す | `doi:10.1234/ABC-007` と `10.1234/abc-007`，PMID 全体，「第1報」は B のみ。PMID の `123456` は 0 件 | 合格 |
| FIND-01・02 | GUI-FIND-03 | 検索項目と範囲を切り替え，件数と引用キーを確認する | 表題「κ」と引用キー `study2024b` は B，掲載誌「雑誌」は A・B，出版年「２０２５」は C。タグ「ｐｈｑ」は A・B，「尺度研究」内では A のみ。「第1報」を抄録から表題に切り替えると 0 件，解除後は 3 件 | 合格 |
| DATA-03，PRIV-01 の一部 | GUI-FIND-04 | 終了後に復旧用コピーと移行後のファイルを読み取り専用で照合する | 著者 3 件，分類 4 件，所属 5 件が一致。両方とも `integrity_check` は `ok`，外部キー違反 0 件。アプリの標準出力・標準エラーは計 0 バイト | 合格 |

## 残課題

Linux での[10 万件の計測結果](p1_performance_ja.md)には，索引作成・再構築の所要時間と作成後の検索速度を分けて記録した。Windows 実機の IME と画面操作の検証が残る。複数条件を組み合わせて保存する機能は P3 で扱う。
