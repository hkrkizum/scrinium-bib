# Scrinium Bib の独立マージレビュー

**結論はマージ保留。** 修正を進めるためのドラフト PR は作成してよいと判断する。特に，ライブラリ・承認した書誌・保存先の対応をサービス側で保証し，画面を閉じた後も必要な処理を完了または再開できるようにしたい。

[R01〜R14 の修正計画と受入条件](../plans/merge-fixes-80-ja.md)

## 対象と手順

- 対象は [refactor/75-headless-services の b395aec](https://github.com/hkrkizum/scrinium-bib/commit/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594)。比較元は [main の 60c0f3c](https://github.com/hkrkizum/scrinium-bib/commit/60c0f3c3c32e23a89707b3ce64b8ec35c63c095a453545885ee5fdf10b0f65a8)。main が祖先で，追加195コミット。Git の改名検出を有効にすると追加271，削除89，変更170，改名377の計907ファイル。差分の空白検査も合格した。
- 3つのサブエージェントが①保存・取込・バックアップ，②GUI と公開サービスの責務・終了処理，③ワークスペースと QA・配布を別々に調査した。主担当が差分，GitHub の実行ログと設定，指摘の呼び出し経路を再確認し，再現用テストを作成した。全件の人手による逐行査読を保証するものではない。
- 対象コミットのアーカイブを別ディレクトリに展開し，合成データ，実際の SQLite，独立した設定領域を使った。製品コードや既存テストは変更していない。追加テストの失敗は，当該テストが要求する安全条件を現行コードが満たさなかったことを示す。
- ここでいう公開 API は Rust から呼べる関数を指す。ネットワークからの操作を想定していない。今回は GUI の通常操作での発生を直接検証していない。公開 API での再現結果と，画面側の静的な調査を区別する。

## 合格している範囲

[Build 53185221328](https://github.com/hkrkizum/scrinium-bib/actions/runs/53185221328) は対象 SHA への手動実行で成功した。全体12分58秒，[checks](https://github.com/hkrkizum/scrinium-bib/actions/runs/53185221328/job/164697875284) は12分33秒，そのうち Full のステップは9分01秒。8ジョブが成功し，公開と配布の予行は対象外だった。

| 観点 | 確認した内容 | 判断 |
|---|---|---|
| ワークスペース | 15パッケージを統合し，通常の既定対象は11。比較用3パッケージは除外。4つのロックファイルと配布版番号を照合 | 現方針を維持。依存取得の問題は下記で扱う |
| 依存方向 | reference-services の内部依存は reference-application と reference-domain。reference-runtime が端末の実装を組み立てる。CLI からの利用，Mille，cargo-bylaw の検査を確認 | 構造の改善は有効。処理の完了条件と入力の組合せは別途検証が必要 |
| 保存と復元 | 添付の復旧元選択，復元時の部分許可，取込の照合，統合履歴と再開に関する変更・既存テストを確認 | 今回確認した範囲でバックアップ形式の追加の破損事例は発見せず。実データ全組合せの復元は未実施 |
| テスト | nextest の QA 関連126件，コア742件，製品793件が成功。コアで4件スキップ。デスクトップ E2E は2ジョブ失敗0，159.23秒。外部 Quarto と RTen の確認も成功 | この件数に追加テストは含まれない。独立した長時間の Performance や基準値の検定は今回の対象外 |
| 配布 | Linux・Windows のパッケージ作成，Ubuntu 22.04・24.04，Windows の検査，[QA complete](https://github.com/hkrkizum/scrinium-bib/actions/runs/53185221328/job/164702740175) が成功 | PR，マージ後の main，タグ再利用の実行結果は別に確認が必要 |
| 依存重複 | 直接依存を2 OS で照合。間接依存について Linux 36，Windows 32 の複数版を承認リストと照合 | 重複ゼロとは異なる。ログ上の保守終了警告も残る。監査警告と脆弱性の検出は分けて評価する |

## マージを止めるべき指摘

### R01・R02　ライブラリをまたぐ書き込みをサービスが拒否しない

- **重複統合を実測**。同じ候補を持つ2件のライブラリを A から B へファイルコピーし，A で Review を取得した。B に対して同じ Review で Merge を実行すると，結果は saved となり A は2件のまま，B の有効文献は1件になった。完全削除の実証ではない。[operations/duplicates.rs L168–203](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/operations/duplicates.rs#L168-L203) は実行のたびに別のパスを受け取り，[operations/duplicates.rs L254–281](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/operations/duplicates.rs#L254-L281) は候補と影響範囲が一致すると統合する。確認したライブラリを識別していない。
- **書誌への出力を実測**。A と B に同名のプロジェクトを作った。B の Worker に A の PublishRequest を送ると，成功通知が届き A のファイルが変更された。[services/worker.rs L60–65](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/worker.rs#L60-L65) が渡した関数が，[services/publishing.rs L154–162](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/publishing.rs#L154-L162) で要求中の db を採用する。応答を受け取ってからクリップボードへのコピーを取り消しても，既にファイルが書き換わっている。
- **到達条件**。いずれも新たに公開された Rust API から操作した。標準画面の通常操作で他のライブラリを変更した事例は確認していない。複数のライブラリを扱うクライアントで，確認後に対象が切り替わると起こり得る。
- **修正と合格条件**。開いたライブラリから発行したセッションに Review，Undo，出力を結び付ける。候補の再照合も継続する。要求中のパスを書き換えて処理を続けると別の同一 ID を出力し得るので，不一致は保存前に拒否する。DB のコピーや同じパスでの置換も試す。誤った対象への操作で両方の DB，ファイル，履歴が不変であることを確認する。

### R03〜R05　承認した書誌と実際に保存する内容が異なっても受け付ける

- **自動更新による置換を実測**。A の CSL JSON を保存し，B の文献・追跡条件と A の出力を Registry::track に渡した。登録に成功し，承認なしの run が Updated を返し，ファイル全体が B の出力と一致した。[services/publishing.rs L201–247](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/publishing.rs#L201-L247) は現行レコードと選択，ファイルとダイジェストをそれぞれ照合する。レコードからそのファイルが生成された事実は照合しない。[services/publishing.rs L291–342](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/publishing.rs#L291-L342) では登録時点から所有者が B なので確認が発生しない。
- **台帳全体の読込不能を実測**。正しい a.json の登録後に，JSON の出力を b.bib として登録すると登録自体は成功し，その後の list は sync-settings で失敗した。[publishing/destination.rs L267–282](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/publishing/destination.rs#L267-L282) で読み出す際に初めて拡張子の不一致を検出する。既存の正常なリンクを含む一覧にも影響する。
- **保存済み引用リストも実測**。文献 A から原稿の Paper を作り，A をごみ箱に移した。persist に確認用として A を渡すと paper-stale で拒否するが，無関係の B を渡すと A を参照するリストが設定に保存された。[formatting/paper.rs L264–289](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/operations/formatting/paper.rs#L264-L289) が別引数の works の鮮度だけを検査する。
- **修正と合格条件**。通常の画面では [formatting/quarto.rs L74–95](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/operations/formatting/quarto.rs#L74-L95) の Bibliography が出力と文献を一体で管理している。これを公開窓口にし，低水準の track を非公開にするか，確認済みの同一スナップショットから出力と所有者を作る。拡張子は台帳の変更前に検査する。原稿では文献順，重複箇所，ID，公開キー，書誌の指紋を照合する。異常系で既存の台帳と出力が維持されることを試験する。

### R06　画面なしで編集して終了すると，プロジェクト書誌だけ古いまま残る

- **実測**。同じ文献に通常の追跡書誌と自動更新を有効にした Quarto プロジェクトを作成した。Worker にタイトル修正を送り，受信側を閉じ，close_library まで待った。DB と通常の書誌は更新済み，プロジェクトの書誌は旧タイトルのままだった。そこで明示的に projects::after_edit を呼ぶと反映された。
- **原因**。[operations/updates.rs L51–63](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/operations/updates.rs#L51-L63) は通常のリンクだけを列挙し，プロジェクトが所有する出力は台帳の対象外。[projects/manage.rs L96–114](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/publishing/projects/manage.rs#L96-L114) を呼ぶ契機が [ui/mod.rs L892–893](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/scrinium-bib/src/ui/mod.rs#L892-L893) と [projects/panel.rs L155–192](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/scrinium-bib/src/ui/projects/panel.rs#L155-L192) に残る。[services/operations.rs L17–29](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/operations.rs#L17-L29) からはその処理の完了を待てない。画面側の「保存して閉じる」でも競合の余地がある。こちらは静的な指摘。
- **位置付け**。main にも画面から起動する処理は存在する。今回明文化した [画面なしの終了契約](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/docs/architecture-ja.md#L63-L71) と，保存後の業務処理を画面に委ねない設計目標に対する未完了項目。
- **修正と合格条件**。サービスが編集確定通知から対象プロジェクトを読み直し，反映または要確認を返す。GUI からの二重起動を除く。画面を閉じても完了を待てること，外部編集，自動更新オフ，アーカイブ済みの出力を保護することを確認する。

### R07　自動索引に未処理の記録が残る前に終了できる

- **実測**。自動索引を有効にし，A の PDF デコードを試験用ワーカーで停止。その間に B に文献1件と PDF を登録し，保存ワーカーを終了して子プロセスを終了した。親の別プロセスから B で Resume を実行した。保存済みの文献は1件あるが，索引は active=0，pending=false で失敗表示もなかった。正常時は2つの索引項目が生成される設定である。
- **原因**。[semantic/jobs.rs L112–124](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/semantic/jobs.rs#L112-L124) の受付はメモリ上のみ。[semantic/jobs.rs L257–270](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/semantic/jobs.rs#L257-L270) で処理を開始してから初めて永続化する。先行する処理で待たされていると，終了時に再開の目印がない。取込履歴が別にあるケースとは区別が必要。
- **修正と合格条件**。保存の確定時に再計算が必要な世代を永続化するか，終了時に受付済みの変更が永続化されるまで待つ。終了時に全推論の完了を強制する必要はない。再起動後に未処理として検出され，自動で本文と PDF の両方を検索できることを確認する。

### R08　検索の合計と先頭ページが PDF フィルターを無視する

- **実測**。添付ありの A と添付なしの B を登録し，上限1件で比較した。Index は With で A，Without で B。Search はどちらでも合計2件かつ先頭が A。通常の GUI の一覧では Index を使用する。
- **原因**。main でテスト専用だった Search が [src/catalog.rs L282–289](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-services/src/catalog.rs#L282-L289) の公開経路になった。[contracts/search.rs L49–70](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-services/src/contracts/search.rs#L49-L70) で pdf が落ち，[src/search.rs L195–205](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-storage/src/search.rs#L195-L205) で All 固定となる。
- **修正と合格条件**。検索述語と件数算出に PDF 条件を適用してからページ分割する。不要な Search を公開面から外す案もある。全件，分類別，ごみ箱，空欄，詳細検索，2ページ目で Index と照合する。

### R09　ワークスペース統合後の初回デスクトップビルドに取得漏れがある

- **条件を限定した再現**。Linux 上で，取得済みの依存から QA 用 data-encoding 2.12.0 だけを除いた一時 Cargo ホームを用意した。製品の依存解決は成功し，最初のコンパイルに到達した時点でテスト用ラッパーで停止した。ライセンス生成を同じ条件で別に実行すると，cargo metadata の offline 指定によりこのパッケージを取得できず失敗した。元のキャッシュに戻すと成功した。完全な空のホームからオンラインでビルドを最後まで実行した試験ではない。
- **原因**。[mise.toml L54–61](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/mise.toml#L54-L61) は製品のみをビルドする。[scrinium-bib/notices.py L245–265](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/scrinium-bib/notices.py#L245-L265) はワークスペース全体を解決する。QA も取得済みの環境や，先に対象のメタデータを取得する [配布ビルド](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/scripts/build/build.nu#L131-L136) では表面化しにくい。
- **修正と合格条件**。ライセンスを埋め込む処理は引き続きオフラインとし，必要な依存の事前取得を library，library:build，単独 E2E，Performance に共通化する。製品のみに解決を限定する設計も検討できる。空の CARGO_HOME で GUI を先にビルドし，再実行をオフラインでも試験する。

## 追加の指摘と優先順位

### 直近の修正に含めたい項目

1. **R10　索引の優先処理ガードを外部から生成できる。実測**。[semantic/jobs.rs L211–224](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/semantic/jobs.rs#L211-L224) の Priority を直接構築して drop すると，デバッグビルドで interactive の減算がオーバーフローした。通常の foreground 経由では発生しない。外部で作れない型にし，ガードの取得と返却が必ず一対になるようにする。リリース版でのカウンター挙動は未実測。
2. **R11　PDF 生成後の終了待ちに上限がない。実測**。[services/word_pages.rs L201–221](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/word_pages.rs#L201-L221) で，出力パイプを閉じた後に47秒待つ代替ワーカーを用いた。45秒の設定を超えて成功が返った。[services/word_pages.rs L106–134](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/word_pages.rs#L106-L134) の監視は読み取り完了で終わり，その後の wait に期限がない。標準ワーカーでハングを観測したわけではない。終了待ちを含めた期限と回収を試験する。
3. **R12　テスト登録の判定が絞り込みを見逃す。模擬設定で確認**。[qa/registration.nu L14–32](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/scripts/qa/registration.nu#L14-L32) で，qa:test:core に CLI だけを通す nextest フィルターを追加しても check-suites が合格した。現行 CI がこのフィルターを使っているわけではない。許容するセレクターを限定し，実際に走ったパッケージ・試験対象と期待集合を照合する。
4. **R13　性能測定が期限切れになると子孫プロセスが残り得る。静的確認とプロセスグループの模擬試験**。[src/process.rs L56–72](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/scrinium-qa/src/process.rs#L56-L72) と [src/environment.rs L101–107](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/scrinium-e2e/src/environment.rs#L101-L107) が別々のプロセスグループを作る。外側の強制停止時に内側の後始末が呼ばれない。レビュー担当の Linux 模擬試験では内側が生存した。アプリ全体での時間切れは未実測。親の期限より先に内側が停止と回収を行うようにし，孫プロセスまで残らないことを試験する。

### 次の設計整理で扱う項目

- **R14　注入した文献検索結果を標準の取込承認まで渡せない。静的確認**。[imports/lookup.rs L174–190](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/imports/lookup.rs#L174-L190) の戻り値は保存層の Preview。[services/imports.rs L142–154](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/imports.rs#L142-L154) は内部フィールドが非公開の [サービスの Preview](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/reference-runtime/src/services/imports/preview.rs#L12) を要求する。標準の HTTP 経路で行う変換を共通化し，代替通信で取得した内容を再取得せずに確認，承認，取込まで通す公開テストを追加する。
- **重複と保守終了警告の管理**。[src/product.rs L68–113](https://github.com/hkrkizum/scrinium-bib/blob/b395aecbd717021e5584ae6d0ef2c672d9173916a608d4f55fb0727dc917f594/crates/scrinium-qa/src/product.rs#L68-L113) の承認条件を維持する。製品設定の監査ログには paste，unsafe-libyaml，ttf-parser，zvariant，zbus_names，zvariant_derive，chrono の警告がある。製品バイナリにすべて含まれることは意味しない。実行時，ビルド時，開発用に分けて上流の更新を追う。

## 判定の範囲

対象コミットでは，再現用に追加した異常系10件がすべて失敗した。通常利用時の失敗率を表す数値ではない。別途，依存キャッシュの対照実験と，登録検査に渡す設定の模擬変更を実施した。初回調査で判明した GitHub のブランチ保護については管理者が別途対応した。PR の検査，マージ後の main，配布物の再利用と再構築の確認はそれぞれ区別する。
