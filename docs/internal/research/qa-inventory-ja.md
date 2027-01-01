# QA移行前の実行経路とE2Eの判定条件

## 調査範囲

対象は `refactor/75-headless-services` のコミット `7e33e02f6befb4866acb98d1310d9e5d8c4907bba5dae4dc48e5835e68c1d2ee` です。作業開始時のHEADもこのコミットで，作業ツリーに変更はありませんでした。`git ls-tree -r --name-only 7e33e02 scripts tests` で，仕様書の19件と79件を照合しました。増減は0件です。以下の旧パスと旧タスク名は，すべてこのコミットでの出典です。移行先は担当する処理を示します。実行結果と移行の完了は別に判定します。

- `tests/` のPythonは72件です。名前が `test_` で始まる50件のうち，`unittest.TestCase` を直接使うのは21件です。`test_*_e2e.py` は20件，3,789行です。補助関数，試験用の入力，起動スクリプトを単体試験の件数に加えません。
- [シナリオ一覧](../../../tests/qa/scenarios.toml)のIDは，旧 `tests/test_library_e2e.py` の `run()` が呼ぶ操作の単位です。旧ファイルと関数は `source` と `function` で追えます。新しい試験の実行名にも同じIDを使います。既定引数と `"odt"` で呼び分ける `word_project` は別のIDです。
- 旧経路では両系統ともPythonが担当します。切替先は `qa:e2e` から起動する `crates/scrinium-e2e/` です。移植後も各IDを1回ずつ照合します。下表の前提，結果，失敗の検出と後始末が揃い，旧補助の参照がなくなった単位から削除できます。試作の部分実行では，ID全体を完了扱いにしません。

## 旧環境での再現条件

旧 `mise run library:e2e` は `library:build` で `crates/scrinium-bib/Cargo.toml` を使い，`--locked --features library --bin scrinium-bib` でビルドします。Cargoのメタデータから取得した出力先の `debug/scrinium-bib` を渡します。`SCRINIUM_E2E_JOBS` または `--jobs` で指定できる値は1と2です。既定は2で，0や3は起動前に終了コード2で拒否します。1の場合は文献，原稿の順です。2の場合は別々のプロセスで並行して実行します。各系統の内部は常に次の表の順です。

| 観測箇所 | 基準コミットでの条件 |
|---|---|
| 環境 | Nixのdesktopシェルから `PATH`，`LD_LIBRARY_PATH`，`FONTCONFIG_FILE` のみ継承します。BIZ UDPGothicとBIZ UDGothicを用い，`SCRINIUM_TEST_VULKAN` のMesa lavapipeを `VK_DRIVER_FILES` に渡します。 |
| 分離 | 系統ごとに一時HOME，`library.sqlite3`，`SCRINIUM_CONFIG_DIR`，XDGの設定，キャッシュ，データ，状態，実行時領域を用意します。既存のDISPLAYや個人の資格情報は渡しません。`LC_ALL=C.UTF-8`，`XDG_SESSION_TYPE=x11`，`LP_NUM_THREADS=2`，`MAGICK_THREAD_LIMIT=1` を指定します。 |
| 画面 | `xvfb-run --auto-display --wait=0` に `-screen 0 1602x911x24 -nolisten tcp -noreset -r` を渡します。`xprop` で既存WMを拒否し，専用のdwmを確認します。Alt+Mで各ウィンドウの領域を1600×890にします。 |
| 起動 | 新規DBはパスを直接指定し，再開時は `--open-existing` を使います。`xdotool` で `^Scrinium Bib - ` に合う可視ウィンドウを探します。ヘッダーの112×28画素でRGBのバイト値が16種類を超えるまで待ちます。 |
| 入力と観測 | キー間隔は70ミリ秒，文字入力は30ミリ秒です。`xclip` で専用画面のクリップボードを読み書きします。`magick import` で前面のウィンドウを切り出し，8ビットRGBの長さが幅×高さ×3に一致するか調べます。 |
| 待機と終了 | `Desktop.wait` は単調時計で25秒を上限とし，失敗した条件を0.1秒間隔で調べます。アプリの早期終了を先に検出します。通常の外部コマンドは5秒以内，Alt+Shift+Cによる通常終了は15秒以内の終了コード0を求めます。後始末では終了を要求して5秒待ち，応答しない子を強制終了します。 |
| 障害の記録 | `target/e2e/jobs-<並列数>-<一意名>/` に系統名のログを残します。アプリの操作中に例外が起きると専用画面を撮り，取得できたPNGを失敗した系統だけに残します。撮影できなくても元の例外を保ちます。各終了コードと所要秒数を表示し，一方でも失敗なら全体を失敗にします。 |

旧ランナーの可視判定はウィンドウ名と画素に依存します。PIDとフォーカスの一致，外側の起動処理の期限，全IDの完走を個別に証明する処理はありません。ログの行数や終了コードだけで移行後の同等性を判断しません。

## 文献と研究の15件

記号Aは題名 `alpine`，入力キー `ridge`，Bは `boreal`，`forest` です。公開IDは読み取り専用SQLiteで `works` と `citation_ids` を結合し，16バイトのトークンを小文字のBase32にして末尾のパディングを除き，先頭に `r` を付けます。製品のコピー処理と独立に計算します。例えば16バイトがすべてゼロなら `raaaaaaaaaaaaaaaaaaaaaaaaaa` です。

| ID | 前提と操作 | 独立した期待値と失敗の検出 |
|---|---|---|
| `library.retired-commands` | 画面操作前にヘッドレスで旧オプションを個別に渡します。 | `--word-pick`，`--word-picker-preview`，`--writer`，`--writer-sample` は各10秒以内に終了コード2を返します。 |
| `library.references` | 空の一覧でヘルプを開閉し，Aを登録します。ごみ箱への移動をEscape，Enter，右ボタンで取り消し，Bを登録します。再起動後にソート，検索，コピー，ビュー保存を行い，再び開きます。 | 各題名が1行だけあり，入力キーが一致し，別々の公開IDが付きます。ごみ箱は空です。各検索前の `pending`，直前のID，誤った行は不合格です。再開直後の先頭はA，保存ビューを選ぶとBです。 |
| `library.workspace` | 未保存の `Workspace` をウィンドウからタブへ移し，設定を開閉します。左右に分割し，区切りを移動してからタブを交換し，切り離します。 | ツールバーと共通の状態表示を保ち，区切りは800→720→800に移ります。折り畳みで他方の幅を変えず，コピーした下書き名と検索文字列 `tabfocus` が一致します。 |
| `library.research` | Bを選び，目的が `Recovery` の `Lakes` を空で作ります。Bを参加させ，判定，数値，国，独自の行列を保存して再開します。 | 初期の表，ボード，行列を照合します。理由のない除外は拒否します。履歴は `join`，`include` の順で注記は `eligible` です。標本数120と国名 `Japan` をDBと画面の両方で照合します。 |
| `library.discovery` | Lakesの複製で `alpine boreal` を意味検索し，モデルがない状態でBM25に切り替えます。全体とプロジェクトで個別に記録します。 | 全体の検索結果は保存できません。プロジェクトの履歴は `Bibliography / Project`，`BM25`，`None`，Bの1件だけです。判定も抽出値も変わりません。 |
| `library.analysis` | 複製に `Boreal!` とPDF，引用，共著情報を加えます。サムネイルを表示し，分析結果をコピーして主題を承認します。 | AからBへの引用とDOI，共著者Wood，3件の有限座標，異なるIDを持つ重複候補1組，未判定の1件だけの優先度を照合します。承認前は不変で，承認後に `Habitat` だけが1件増えます。 |
| `library.review` | 複製で全文の判定をやり直し，Medlineの重複を記録します。PRISMA図から研究へ戻り，検索欄を編集してから履歴を保存します。 | 理由のない除外を拒否し，未入手と採用の履歴を保ちます。TSVの冒頭は2，1，末尾は1，1です。SVGを解析し，`Study-01` を照合します。記録する語は実行した `boreal` です。 |
| `library.appraisal` | 複製で `Intervention` の開始時の測定値0を12に訂正し，リスクを記録して測定値を消します。 | DBの測定値は単位 `pts` の1件から0件になります。リスクの6項目 `Local`，`v2`，`Score`，`Missing`，`Low`，`Complete` は変わりません。 |
| `library.extraction` | 複製に本文，画像，リンク切れのPDFを用意します。検索し，数値の根拠を確定します。再起動後に未保存の121を入力し，PDFを開いてから内容を差し替えます。 | 本文5ページ目だけの `120 participants` と強調範囲を照合します。未確定では保存せず，確定後の値120，印刷ページS3，位置，ハッシュを保ちます。下書き121は残り，差し替え後は警告します。 |
| `library.projects` | 共有DBでReviewを作成し，右クリック，複数行，再起動，連続コピー，章の照合，外部編集，コピー専用への切替，既存BibTeXの承認を試します。 | 単独キーのコピーでは出力は空です。引用順はA，Bで，CSL JSONはB，Aの各1件です。照合や修復の下見は原稿を変更しません。競合時はファイルとクリップボードを保持します。既存BibTeXは原文にAだけを追記します。 |
| `library.output` | 出力タブでNLMとAPAを選び，行を連続で変更します。書式一覧を折り畳み，編集の取消と複製を試します。 | NLMの `(1)` と `1. alpine.`，APAの `(Alpine, n.d.)` と `boreal. (n.d.).` を照合します。検索語と編集途中の接頭辞を保持し，複製後の書式も選択できます。 |
| `library.sidebar` | タグを折り畳み，Aだけに `focus` を付けます。アイコンから `review` に改名し，`zebra` を先頭にして再起動します。 | DBの割当はAだけです。TOMLの順序と再起動後の先頭名が一致し，名前順に戻すと手動順が消えます。 |
| `library.writing` | Aの引用にページ144を指定して `Article` に保存し，145に直して閉じます。再開後に同じ文献を再引用し，追跡出力と一覧転送を試します。 | 空の名前，既存ファイルの上書き，承認前の転送を拒否します。177は別の引用位置で，147を破棄しても145が残ります。出力はページを含まないAの1件で，転送は保存一覧やクリップボードを変えません。 |
| `library.recovery` | Aに管理対象のPDFを付けます。バックアップの取消と確定を試し，別の空の場所へ復元します。原DBと設定と添付を一時的に退避して再開します。 | 下見で出力せず，空でない復元先を拒否します。版，件数，完全性，外部キー，公開ID，PDFのバイト列，保存ビューと文献表を照合します。自動出力の登録は元のDBだけに残ります。 |
| `library.updates` | 復元後，追跡登録が1件だけであることを確かめ，原DBのAの題名を `revised` に変えて開きます。 | 登録済みのJSONに新しい題名が現れます。復元先のJSONが1バイトでも変わると失敗です。 |

`library.references` ではツールバー，右クリック，選択範囲のコピーも比較します。列幅を189にしても並べ替えは変わりません。年が同じ場合に第2条件を使い，優先順位を変更してからCtrl+0で登録順へ戻します。保存する `Draft` の条件は題名が `boreal`，PDFなし，年と題名の順で各降順です。`library.discovery` から `library.extraction` はそれぞれ別の複製を使います。後続のプロジェクト，出力，執筆，復元には元の共有DBと設定を引き継ぎます。

## 原稿と設定の15件

原稿用の画面とHOMEは文献用から独立しています。`project-docx` と `project-odt` の表記例の `ID` は，登録時に計算した公開IDを表します。実際のOfficeやWriterを起動する試験はこの系統の件数に含めません。

| ID | 前提と操作 | 独立した期待値と失敗の検出 |
|---|---|---|
| `manuscripts.panel` | 空のライブラリのヘッダーから合成DOCXを開き，画面の比較結果をコピーして閉じます。 | `Cloud atlas` を含み，元のウィンドウに戻ります。DOCXのバイト列は変わりません。 |
| `manuscripts.commands` | 不正な設定で起動します。保存と衝突する割当，2段階の検索キー，パレット，ヘルプを試します。 | 不正なファイルを上書きせず，Ctrl+Sを拒否します。再開後はCtrl+K，Ctrl+Fで `persisted` をコピーできます。待機表示はEscapeで消え，既定に戻すと上書き設定も消えます。 |
| `manuscripts.repair` | 専用DBの `cedar` と旧キー `forest` を用意します。提出前の確認から修復を承認し，再起動後に原稿を再検査します。 | 公開IDの変更と承認前の変更を拒否します。承認後は別名が公開IDに結び付き，`[@forest]` と検査結果の `forest` が一致します。文献表も原稿も変わりません。 |
| `manuscripts.project-docx` | 専用DBに `alpha` を登録し，DOCXをDraftに指定します。Pandocへの変更を一度取り消し，差分を承認して再開します。 | 取消後は `[[cite:ID--Alpha]]` のままです。承認後は `[@{ID--Alpha}]` で，形式は `word`，キーは1個です。パスと原稿が変わると失敗です。 |
| `manuscripts.project-odt` | 別の専用DBでODTをDraftに指定します。無効な区切り `abc` の後に独自の区切りを指定し，承認して再開します。 | 不正入力は警告とともに残り，承認まで登録は変わりません。再開後は `{{ref:ID--Alpha}}`，形式は `odt`，キーは1個で原稿は不変です。 |
| `manuscripts.documents` | `--word-docx-check` に通常，グループ，CWYW混在，Zotero混在の4原稿を個別に渡します。 | 標準版は全パーツが一致し，CSL版は命令を保ちフィールドをロックします。表示は1，2，1で，文献表と復旧用BibTeXは各1件です。提出版には結合情報を残さず，混在原稿では失敗して出力しません。 |
| `manuscripts.drafts` | `add-in-free` に分割マーカーを持つDOCXを作り，`--draft` で出力します。ZIP，XMLとPDFワーカーの応答を読みます。 | 3形式の段落と1ページのPDFは1，2，1の順です。標準版とCSL版は引用命令3件と文献表1件を保ち，CSL版だけロックします。提出版に結合情報が残る場合，古いPDFがある場合，原本が変わる場合は失敗です。 |
| `manuscripts.draft-panel` | 直前の原稿で引用と本文を選択し，幅540と400で拡大，診断，移動を試します。破損，不明キー，正常版の順に置き換えます。 | `First (1) end` をコピーできます。破損後も直前の `Alpha sample` と位置を保ちます。診断2件と未解決のマーカーを表示し，修復後に同じ参照を再表示します。 |
| `manuscripts.find` | 同じプレビューで本文の `first` と `@Alpha` を検索します。固定と切り離し，逆引き，Betaを除いた改訂版への置換を試します。 | 次と前の強調箇所が一致し，タブ内外で検索欄を開閉できます。改訂後に末尾を表示し，未使用キーの一覧を開閉できます。試験後は入力を戻します。 |
| `manuscripts.scroll` | ファイル監視を無効にして3ページの原稿を開きます。指定移動，前後移動，ホイール，倍率変更，再表示，同じサイズと更新時刻での短縮を試します。 | 初期のページ番号は1で，3→2→3の各ページを画素で区別します。再表示で3ページ目と原寸が戻り，差し替えると1ページ目に戻ります。 |
| `manuscripts.odt` | 別の `odt-draft` でODTを出力します。画面を開いたまま `MissingKey` がある原稿に差し替え，元に戻します。 | 先頭のmimetypeは無圧縮です。無関係なパーツ，分割引用，文献表，PDFを照合します。DOCXや古い出力は認めません。画面はAlpha，不明キー，Betaの順で，原稿は元の内容に戻ります。 |
| `manuscripts.licenses` | 共通DBのライセンス一覧で本文を選択してコピーし，`cSl` と `foxit` で絞り込みます。 | コピーがルートのLICENSEと引用用NOTICEの全文に一致します。フォントにはFoxitとPDFiumの表記があり，閉じると元のヘッダーに戻ります。 |
| `manuscripts.theme` | 設定のグループを折り畳み，ダーク設定の取消，保存，再起動，ライトへの復帰を試します。 | 取消では白のままです。保存後と再起動後は設定が `dark` で，ツールバーの色は `1b2735` です。ライトに戻すと `ffffff` に戻り，設定値は消えます。 |
| `manuscripts.font` | BIZ UDGothicを検索して見本を表示します。取消，Escape，保存，再起動の後，存在しないフォント名に変えます。 | 取消とEscapeでは保存しません。保存時と再開後のヘッダーは一致します。未導入のフォントでは既定の表示に戻り，指定した名前は消えません。 |
| `manuscripts.language` | 日本語から英語への変更を取り消してから保存し，再起動後に日本語へ戻します。両言語と略記でパレットを検索します。 | 取消時は日本語です。保存後も `preserved` が残り，設定とヘッダーが一致します。英語，日本語，`nwprj` のいずれも最初の候補で新規プロジェクトを開けます。 |

## 98件の移行先と削除条件

この表のPythonは移行中の処理です。テストの呼び出し先を変更する際は，対応する成功例と失敗例の結果を照合し，呼び出し元と実行一覧も更新します。表中の「維持」は入力などを元の場所に残す意味です。「画面試験」は `crates/scrinium-e2e/`，「計測」はNu側の実行制御とRust側の計測・判定を指します。自動化のテストは `tests/` の各分野，Rustの単体試験は担当クレートに置きます。

### 開発，ビルド，配布の19件

| 旧パス | 旧呼び出し元 | 移行先と引き継ぐ条件 |
|---|---|---|
| `scripts/dev.nu` | direnv，開発者，CI | 維持。実行権限，一時flake，default・desktop・crossと検査を保ちます。 |
| `scripts/git-hooks/prepare-commit-msg` | `setup:hooks` | 維持。実行権限，main保護，シェル外からの起動とQA失敗の伝播を確認します。 |
| `scripts/check-setup.nu` | setup，flake check，dev.nu | `scripts/dev/` でSQLiteと画面用の依存物を確認します。 |
| `scripts/welcome.nu` | direnv，shellHook，mise，setupのキャッシュ | `scripts/dev/` へ移し，監視対象と一時flake，キャッシュキーを合わせます。 |
| `scripts/task-menu.nu` | mise | `scripts/dev/` でメニューとタスク名を合わせます。 |
| `scripts/create_pr.nu` | PR，PR試験 | `scripts/dev/` で一時worktreeを使い，検査失敗時にはpushしません。 |
| `scripts/build.nu` | build，library:build，dist.nu | `scripts/build/` で両OSのビルドとcrossへの再起動を確認します。 |
| `scripts/linux-runtime.nu` | build.nu，test-dist.nu | `scripts/build/` に置き，LinuxのABIと依存物を検査します。 |
| `scripts/ubuntu-22.04.sha256` | linux-runtime.nu | `scripts/build/` の固定ハッシュを移動前後で照合します。 |
| `scripts/windows-imports.nu` | build.nu，test-dist.nu | `scripts/build/` で未知のDLLを拒否します。 |
| `scripts/dist.nu` | dist-workspace.toml，dist，test-dist.nu | `scripts/release/` でstage，plan，展開後の検査を保ちます。 |
| `scripts/release_version.py` | version:check，version:bump，Build，dist.nu，版試験 | `scripts/release/` のNuで書式保持，更新失敗時の復元，タグとlockfileの一致を検査します。 |
| `scripts/windows-installer.nsi` | dist.nuのmakensis | `scripts/release/` でユーザー単位の導入と削除を確認します。 |
| `scripts/check-architecture.nu` | architecture:check | `scripts/qa/` に置き，desktopでcargo-bylawを実行します。 |
| `scripts/yomiyasu.nu` | lint:yomiyasu | `scripts/qa/` から外部の文書検査を呼びます。 |
| `scripts/yomiyasu.toml` | yomiyasu.nu | `qa/yomiyasu.toml` に検査形式，除外対象，失敗条件を移します。 |
| `scripts/test-create-pr.nu` | test:PR | `tests/dev/` に置き，一時Gitリポジトリで検査します。 |
| `scripts/pr-fixture.nu` | test-create-pr.nu | `tests/dev/` で模擬ghをコピーして使います。 |
| `scripts/test-dist.nu` | lint:dist | `tests/distribution/` に軽量の配布計画，ABI，DLL，帰属表示の検査を移します。 |

### 自動化，規約，ワーカーの17件

| 旧パス | 旧呼び出し元 | 移行先と引き継ぐ条件 |
|---|---|---|
| `tests/ci_scope.py` | Build，範囲試験，性能CI試験 | `scripts/ci/scope.nu` で差分を判定し，不明時にFullを選びます。 |
| `tests/ci_release.py` | Build，公開試験 | `scripts/ci/release.nu` で同じSHAの成功と出所を検査します。 |
| `tests/ci_cache.py` | 共通setup，性能CI試験 | `scripts/ci/cache.nu` でstart，cargo，reportと出力を保ちます。 |
| `tests/ci_performance.py` | Performance，run.py，性能CI試験 | `scripts/ci/performance.nu` に時刻と入力の検査を移し，シナリオ一覧は計測と共有します。 |
| `tests/test_ci_scope.py` | lint:ci，Build | `tests/ci/` でPR全体と複数コミットのpushを検査します。 |
| `tests/test_ci_release.py` | lint:ci，Build | `tests/ci/` で再利用，再構築，公開拒否を区別します。 |
| `tests/test_ci_performance.py` | lint:ci | `tests/ci/` に予定とキャッシュの検査を分けます。 |
| `tests/architecture.py` | lint:architecture，check-architecture.nu，構造試験 | `scripts/qa/` からMilleとcargo-bylawを起動し，依存グラフを検査します。 |
| `tests/rust_policy.py` | test_rust_policy.py | `scripts/qa/` とRustで条件付きコンパイルの対象も検査します。 |
| `tests/test_architecture.py` | lint:coverage | `tests/quality/` で各層への所属とCargoの直接依存を照合します。 |
| `tests/test_rust_policy.py` | lint:rust-policy | `tests/quality/` でマニフェストと禁止構文の違反を検出します。 |
| `tests/test_desktop_boundaries.py` | lint:ci | `tests/quality/` でデスクトップからサービスへの依存を検査します。 |
| `tests/test_ui_catalogs.py` | lint:ci | `tests/quality/` で言語別の翻訳を照合します。 |
| `tests/test_documentation.py` | lint:ci，Build | `tests/quality/` でリンク，見出し，画像と見本の引用を照合します。 |
| `tests/test_release_version.py` | lint:ci | `tests/release/` で更新と巻き戻しの失敗例を残します。 |
| `tests/test_notices.py` | test-dist.nu | `tests/release/` で間接依存，RTen，WordCraftとフォントの帰属を確認します。 |
| `tests/test_semantic_worker.py` | lint:ci | `reference-runtime` の通信試験と任意のONNX連携の試験に分け，不正グラフ，精度，ハッシュと非有限値を検出します。 |

### 画面，原稿，書誌の30件

「文献」「原稿」はそれぞれ旧 `library`，`manuscripts` での呼び出しです。先のID表にある期待値に加え，次の参照元をすべて切り替えてから削除します。

| 旧パス | 旧呼び出し元 | 画面試験での担当 |
|---|---|---|
| `tests/test_library_e2e.py` | library:e2e，両系統，画面ベンチマーク，desktop.py | 入口，隔離，操作，文献の登録と検索を分離します。 |
| `tests/test_e2e_runner.py` | lint:ci | 画面を使わず，並列数，分離，失敗集約，画像と過渡的な描画を検査します。 |
| `tests/test_views_e2e.py` | 文献，復元 | ソート，部分選択と保存ビューを照合します。 |
| `tests/test_workspace_e2e.py` | 文献 | タブ，画面分割，フォーカスを照合します。 |
| `tests/test_research_e2e.py` | 文献，探索，分析 | 参加，判定，抽出値の照合を共通化します。 |
| `tests/test_discovery_e2e.py` | 文献 | 検索の範囲と結果の記録を検査します。 |
| `tests/test_analysis_e2e.py` | 文献 | グラフ，地図，重複，順位，主題を検査します。 |
| `tests/test_review_e2e.py` | 文献 | 全文の判定と検索履歴を照合します。 |
| `tests/test_appraisal_e2e.py` | 文献 | 測定値とリスクの独立性を確認します。 |
| `tests/test_extraction_e2e.py` | 文献，分析，desktop.py | PDFの生成，本文検索と根拠を分けます。 |
| `tests/test_projects_e2e.py` | 文献，原稿 | Quarto，DOCX，ODTの登録とコピーを検査します。 |
| `tests/test_project_scan_e2e.py` | 原稿，プロジェクト，起動試験 | 章の検査，修復の承認と再検査を扱います。 |
| `tests/test_output_e2e.py` | 文献 | 出力形式，プレビューと書式の管理を扱います。 |
| `tests/test_sidebar_e2e.py` | 文献 | タグの割当と並べ替えを照合します。 |
| `tests/test_writing_e2e.py` | 文献，出力，復元，原稿比較，章の検査，起動試験 | 編集，出力と画面の安定待ちを分けます。 |
| `tests/test_recovery_e2e.py` | 文献 | 復元と追跡出力の登録を照合します。 |
| `tests/test_commands_e2e.py` | 原稿 | パレットとキーの割当を調べます。 |
| `tests/test_licenses_e2e.py` | 原稿 | 使用許諾と帰属を照合します。 |
| `tests/test_theme_e2e.py` | 原稿 | 配色の保存と復帰を調べます。 |
| `tests/test_font_e2e.py` | 原稿 | フォントの選択と代替を確認します。 |
| `tests/test_language_e2e.py` | 原稿 | 言語変更と2言語の検索を試します。 |
| `tests/test_word_documents.py` | 原稿，DOCX比較，複数原稿，草稿，検索 | 画面操作とフィールド付き原稿の検査を分けます。 |
| `tests/test_word_drafts.py` | 原稿，配布，ODT，プロジェクト，検索，移動，計測 | 入力，独立した出力検査，画面操作を分けます。 |
| `tests/test_odt_drafts.py` | 原稿，配布，プロジェクト，計測 | ODTの生成，出力，改訂，配布用のワーカー検査を分けます。 |
| `tests/test_word_find.py` | 原稿 | 反復引用と未使用キーを検査します。 |
| `tests/test_word_scroll.py` | 原稿 | ページ，倍率と監視なしの置換を調べます。 |
| `tests/legacy_docx.py` | test_word_saved.py | 旧識別情報と引用の復元を検査します。 |
| `tests/test_word_ooxml.py` | test:docx | 画面なしでOOXMLの関連付けと破損例を検査します。 |
| `tests/test_word_saved.py` | test:docx | 画面なしで旧形式，分割した文字列と欠損を検査します。 |
| `tests/test_quarto.py` | test:quarto，BuildのPandoc | HTMLとDOCXで引用3組，引用4件，文献3件を照合します。元版と修正版，3形式，公開ID，継続と位置指定を区別します。 |

### 配布検査の6件

| 旧パス | 旧呼び出し元 | 移行先と引き継ぐ条件 |
|---|---|---|
| `tests/test_distribution.py` | dist.nu，test-dist.nu，Windows，原稿，PDF生成と比較 | `tests/distribution/` と独立したRust検査に分け，内容，帰属，書式，PDFの色と文字，DOCXとODTの通信を検査します。 |
| `tests/test_linux_startup.py` | BuildのUbuntu | 同じ配布検査でldd，ldconfigとXvfbを使い，不足を補うツールがない状態で選択画面を確認します。 |
| `tests/windows_startup.py` | BuildのWindows，起動試験 | 展開した実行ファイルのPID，可視性，DB名，リサイズ，待機時のメモリを測ります。 |
| `tests/test_windows_startup.py` | lint:ci | ウィンドウの誤選択と常駐量，コミット量の混同を検出します。 |
| `tests/test_windows_installer.py` | BuildのWindows | 既定と指定先の導入，競合時の拒否，再導入と利用者のファイル保持を検査します。 |
| `tests/windows_wizard.py` | インストーラ試験 | 対話ページを確認し，導入前に取り消します。Windows固有の操作を他のOSから分離します。 |

### 計測と基準値の18件

| 旧パス | 旧呼び出し元 | 移行先と引き継ぐ条件 |
|---|---|---|
| `tests/bench_library_screen.py` | 計測のscenarios.py，desktop.py，個別実行 | 画面試験で入力から最初の結果の描画までを測ります。準備とコピーの検証は計測外です。 |
| `tests/bench_word_many.py` | perf:manuscripts，メモリ試験 | 画面試験で5原稿の区別，原本と終了後の状態を調べます。 |
| `tests/bench_word_preview.py` | bench_word_screen.py，個別実行 | 画面試験でWordCraftのページ処理をUIとCSLから分けて測ります。 |
| `tests/bench_word_screen.py` | scenarios.py，文献と複数原稿の計測，メモリと画面の試験 | 画面試験で幅540の表示，保存，再表示，待機を測ります。 |
| `tests/performance/run.py` | perf各種，Performance，collect.py，計測試験 | 計測の順序，準備，判定，報告を分けます。旧ログの形式，必須条件と失敗の伝播を維持します。 |
| `tests/performance/desktop.py` | scenarios.pyの子プロセス，試験 | 画面試験と共通のドライバーで開閉，描画と資源の解放を確認します。 |
| `tests/performance/scenarios.py` | run.py，試験 | 計測に必要なビルド，単調時計，期限，プロセス群の停止と件数確認を維持します。 |
| `tests/performance/observation.py` | desktop.py，scenarios.py，原稿計測，試験 | 所有するプロセスだけの購読，処理要求，子の寿命を記録します。 |
| `tests/performance/metrics.py` | run.py，collect.py，scenarios.py，原稿計測，試験 | 中央値，p95，初期区間を除いた常駐量の推移と欠測を区別します。 |
| `tests/performance/allocation.c` | scenarios.py | 維持。計測専用のヒープ観測に限定し，製品に同梱しません。 |
| `tests/performance/baselines.json` | run.py | 維持。レビュー済みの比較基準です。候補の生成時には上書きしません。 |
| `tests/performance/collect.py` | 手動の収集，基準値試験 | `scripts/ci/collect-performance.nu` でghを呼び，Rustで来歴と条件を照合します。進捗表示と候補生成を維持します。 |
| `tests/test_desktop_metrics.py` | lint:ci | 画面試験の単体試験で解放の重複や漏れを検出します。 |
| `tests/test_perf_driver.py` | lint:ci | 計測手順と異常時の後始末を検証します。 |
| `tests/test_performance.py` | lint:ci | 計測の統計値，欠測と判定の境界を検証します。 |
| `tests/test_word_memory.py` | lint:ciとtest:docx | 画面試験に集約し，2つの旧経路で重なった単体試験を1回だけ数えます。 |
| `tests/test_word_screen.py` | test:docx | 画面試験に合成原稿と測定条件の検証を移します。 |
| `tests/test_perf_baseline.py` | lint:ci | `tests/ci/` とRustで重複，欠測，CPUや条件の違いを検出します。 |

旧収集処理は公開mainの定期実行と手動実行を受け入れます。対象はstandardとweeklyです。実行ID，試行番号，SHA，CPU，測定版，順序を照合します。同じ条件の異なる実行が5件必要です。個別の実行や比較できない結果は基準値に加えません。

### 固定入力，試験用プロセス，旧実験の8件

| 旧パス | 旧呼び出し元 | 移行先と引き継ぐ条件 |
|---|---|---|
| `tests/fixtures/continued.qmd` | test_quarto.py | 維持。継続行の読み取りを確認します。 |
| `tests/fixtures/smoke.qmd` | test_quarto.py | 維持。HTMLとDOCXを出力します。 |
| `tests/fixtures/references.json` | test_quarto.py，references.rs | 維持。3件の文献の期待値を読みます。 |
| `tests/fixtures/references.rs` | reference-citationの例と文書試験，reference-storageの試験 | 維持。`#[path]` とJSONの `include_str!` を確認します。 |
| `tests/fixtures/interruption.rs` | reference-storageの退避，バックアップ，転送試験とreference-runtime | 維持。中断時の処理を確認します。 |
| `tests/workers/index_worker.py` | reference-runtimeのtests/indexing.rs | Rustの試験用プロセスへ移し，PDFの通信，Candleの行単位の応答と停止を確認します。 |
| `tests/workers/manuscript_worker.py` | reference-runtimeのservices/operations/documents/tests.rs | Rustの試験用プロセスへ移し，整形済みODT，ページ応答，PDF出力時の差し替えを確認します。 |
| `tests/sort_probe.py` | 旧版の手動実験 | `experiments/sort-0.5/` に分離します。読み込みだけで10万件を作らず，旧スキーマの再現とSQLの比較を分けます。 |

旧ワーカー2件は実行可能ファイルで，Rust側が `include_bytes!` で読み込みます。テスト資産の移動だけでは置換できません。呼び出し元と起動方法を一緒に変え，通信の失敗を検出してから削除します。

## Pythonの残り50件と外部依存

追跡するPythonは合計123件です。前の表にある73件のほかに，比較用11件，製品関連2件，実験32件，外部スキル5件があります。旧Ruffの検査対象は `scripts/`，`tests/` と次のクレート内の計86件です。実験を追加する場合は，検査と修正を同じ対象にします。

| 旧パス | 用途，呼び出し元，継続条件 |
|---|---|
| `crates/docx-compare/compare.py`，`crates/docx-compare/test_compare.py` | 手動の2系統の往復比較とcompare:checkです。合成文書とパーツの照合，プロセス実行はRustとNuへ移します。旧原稿の補助を参照します。 |
| `crates/pdf-compare/analyze.py`，`crates/pdf-compare/test_analyze.py` | 手動の文字，領域，画像の差の解析とcompare:checkです。NumPyとPopplerを使う解析部分とその専用試験は継続できます。 |
| `crates/pdf-compare/gaps.py`，`crates/pdf-compare/test_gaps.py` | 上の解析を使う文字間隔の推定とcompare:checkです。複雑な解析とその試験に限定します。 |
| `crates/pdf-compare/measure.py`，`crates/pdf-compare/test_measure.py` | 手動の起動，計測，単純集計とcompare:checkです。計測区間と集計結果の一致を確認後，NuとRustへ移します。 |
| `crates/pdf-compare/check_viewer.py` | 手動で配布物のPDFを検査します。配布試験の通信補助を参照するため，Rustの独立検査とともに切り替えます。 |
| `crates/pdf-compare/fixtures.py`，`crates/pdf-compare/public_cases.py` | 手動でReportLab，Pillowと日本語フォントによる入力，Popplerの比較資料を作ります。通常の入力生成とハッシュ照合はRustとNuへ移します。 |
| `crates/reference-runtime/embedding.py` | 任意の製品連携です。engine.rsが埋め込み，外部のPythonでONNX Runtime，NumPy，tokenizersを使います。ワーカー試験と推論実験も参照します。代替時はモデルの検証，精度と通信を確認します。 |
| `crates/scrinium-bib/notices.py` | 製品のbuild.rsがpython3で起動します。帰属試験と配布検査も参照します。依存の列挙，ライセンス本文，フォントと追加条項の一致を確認するまで維持します。 |

### 実験の32件

下表の旧パスは `experiments/<実験ID>/` に入力と結果を伴って移す対象です。起動は各実験の手順，`test_` は各実験の専用試験です。分析と機械学習の比較を継続する場合にも，単純な実行制御と通常の検査は移行対象に残します。11グループのうちsearch61は結果だけで，Pythonはありません。

| 旧パス | 依存先，用途と判断 |
|---|---|
| `docs/internal/probes/atlas57/atlas.py`，`docs/internal/probes/atlas57/test_atlas.py` | OA150とE5のクラスタリング，順位を分析します。Rustのテンプレートを使う起動部分はNuへ移します。 |
| `docs/internal/probes/db51/run.py` | DuckDBとSQLiteを比較するRustコードを生成します。一時環境での実行はNuへ移します。 |
| `docs/internal/probes/discovery56/fixture.py` | onnxとtokenizersで5次元の入力を作ります。モデル比較専用の部分を区別し，一般の入力生成はRustへ移します。 |
| `docs/internal/probes/inference64/bench.py`，`docs/internal/probes/inference64/lengths.py`，`docs/internal/probes/inference64/rankings.py`，`docs/internal/probes/inference64/test_bench.py` | NumPy，tokenizers，search62と製品の埋め込み処理を使い，推論や順位を比較します。 |
| `docs/internal/probes/inference64/int8.py`，`docs/internal/probes/inference64/token_ids.py` | 前者は製品の任意エンジンとspecter52，後者はbenchとRustの比較クレートで推論条件を照合します。 |
| `docs/internal/probes/oa-library52/run.py`，`docs/internal/probes/oa-library52/test_library.py` | oa52のcorpusを使います。Rustコードのコンパイル，入力の検査とバックアップ作成はNuとRustへ移します。 |
| `docs/internal/probes/oa52/attribute.py`，`docs/internal/probes/oa52/corpus.py`，`docs/internal/probes/oa52/verify.py`，`docs/internal/probes/oa52/test_corpus.py` | Europe PMCの標本，帰属，ページ抽出とPDFの照合です。標本の分析を分け，単純な照合と取得はRustとNuへ移します。 |
| `docs/internal/probes/oa52/package_db.py`，`docs/internal/probes/oa52/test_package_db.py` | specter52の結果，関連度とベクトルを統合します。分析用データと通常のファイル検査を分けます。 |
| `docs/internal/probes/pdf51/run.py` | 一時コピーにRustの計測試験を組み込みます。起動はNuへ移します。 |
| `docs/internal/probes/search51/e5.py`，`docs/internal/probes/search51/probe.py`，`docs/internal/probes/search51/test_e5.py`，`docs/internal/probes/search51/test_search.py` | NumPy，ONNX Runtime，tokenizersと動的に読み込むscikit-learnで検索手法を比較します。 |
| `docs/internal/probes/search62/measure.py` | specter52，製品の埋め込み処理とNumPyを使い，OA150で推論ワーカーを比較します。inference64も参照します。 |
| `docs/internal/probes/specter52/compare.py`，`docs/internal/probes/specter52/encode.py`，`docs/internal/probes/specter52/test_compare.py`，`docs/internal/probes/specter52/test_encode.py` | E5とSPECTERの比較です。NumPy，PyTorch，adapters，ONNX Runtimeとtokenizersを使います。 |
| `docs/internal/probes/specter52/fulltext.py`，`docs/internal/probes/specter52/sensitivity.py`，`docs/internal/probes/specter52/test_fulltext.py`，`docs/internal/probes/specter52/test_sensitivity.py` | 同じ実験のcompareとencodeに基づいて全文の寄与と感度を分析します。 |

### 外部ツールと起動経路

- 文書検査は `.agents/skills/yomiyasu/scripts/yomiyasu_lint.py` と `.agents/skills/yomiyasu/scripts/markdown_visibility.py` を使います。同じ配布元の `.agents/skills/yomiyasu/scripts/yomiyasu_check.py`，`.agents/skills/yomiyasu/scripts/yomiyasu_diff.py`，`.agents/skills/yomiyasu/scripts/yomiyasu_hook.py` は外部の補助です。これらは自前の移植対象から除きます。
- 旧 `flake.nix` は既定とcrossにpython3，desktopにNumPy付きのpython3を用意します。環境確認と起動表示にも版の取得があります。RuffはPythonソースの検査，文書ツールと帰属生成はPythonの実行が必要です。WindowsのBuildとdist.nuにはPythonの `zipfile` による展開もあります。
- 旧CIはNixの準備前にBuildで版と範囲，Performanceで実行条件，共通setupでキャッシュを扱います。Nuへの移行では，キャッシュがない場合も固定版の起動と検証が先に完了することを確認します。Nuの `use` ではbuild.nuとtest-dist.nuがLinuxとWindowsのモジュールを共有します。PR試験は一時worktreeへファイルをコピーします。
- ソースの依存と実行環境の導入状況は別々に確認します。ここにあるのは追跡対象の調査です。外部モデル，実論文，両OSの配布物での動作を実測した結果は含みません。

## 循環参照の再検査

Pythonの構文木から関数内を含む `import` と `from … import` を抽出しました。同じディレクトリと `tests/` のローカルモジュールを解決し，互いに到達できる組を集めました。2件以上の強連結成分は1組，次の15件です。表記は `tests/` からのモジュール名です。

| 区分 | 構成要素 |
|---|---|
| 入口と配布 | `test_library_e2e`，`test_distribution` |
| 研究 | `test_analysis_e2e`，`test_appraisal_e2e`，`test_discovery_e2e`，`test_extraction_e2e`，`test_review_e2e` |
| ウィンドウ，プロジェクト，復元 | `test_workspace_e2e`，`test_projects_e2e`，`test_project_scan_e2e`，`test_recovery_e2e` |
| 原稿 | `test_odt_drafts`，`test_word_drafts`，`test_word_find`，`test_word_scroll` |

例えば抽出試験は配布試験からPDF生成を読み込み，配布試験は草稿の生成を読み込みます。草稿試験は入力操作を実行入口から読み込み，その入口が抽出試験を呼びます。遅延した読み込みで実行できる場合もあり，循環だけから起動障害やメモリリークは推定できません。

`sys.path` の変更，`runpy`，外部プロセス，Rustからの埋め込み，Nuの呼び出しは別に参照元を調べました。特に計測側のcollect.pyはrun.pyを，run.pyはCIのCASESを参照します。この依存は上の15件とは別に解消します。未知の動的参照を網羅する検査ではありません。

移行後は残存するPythonで同じ解析を行い，強連結成分と入口への逆参照を再確認します。Rust側ではシナリオから画面操作，ドライバーへの依存方向を検査します。配布検査からの逆参照が残る間は，文献登録だけを移植しても旧循環の解消とは数えません。

## 一覧の照合結果

作業前は一覧が存在せず，照合が失敗しました。追加後は基準コミットの `run()` から抽出した関数と呼び出し順，定義元，両系統のID，観測条件の有無を照合しました。文献15件と原稿15件に重複と欠落はありません。旧起動処理の画面不要の単体試験6件は合格しました。この件数は実画面の完走数とは別に扱います。
