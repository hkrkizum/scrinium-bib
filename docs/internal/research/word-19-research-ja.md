# Word 連携の方式と引用データの調査

> 以下は Word COM アドインを試作した時点の調査です。その後の[保存済み DOCX の検証結果](../reviews/docx-25-results-ja.md)と[原稿プレビューの設計](../plans/v0.10.x-plan-ja.md)も参照してください。

Windows デスクトップ版 Word のリボンから，Scrinium Bib の文献を検索し，引用を挿入・編集できるようにする。第一候補は **Rust 製のネイティブ COM アドイン** とする。Word 内で動く DLL はリボンと文書操作を担当する。検索画面，データベース，書誌の整形は本体に残す。

本資料は v0.5.3（`d2a8f95`）の実装と公開資料を照合した設計判断である。Word による DLL の読込み，文書の保存・再読込，純正アドインでの変換は，それぞれ実機での検証を要する。実装の順序と合格条件は [v0.6.x 計画](../plans/v0.6.x-plan-ja.md)にまとめる。

## 既存の機能と課題

[初期要件](../plans/rust_reference_manager_requirements_ja.md)の WORD-01～06 は対象文書の確認，Word 標準の引用・文献一覧，訂正，混在防止，中断を扱う。ADD-01 はリボン操作，EN-02 は純正 EndNote による任意の変換試験を扱う。アドインの実装方式と文書内の引用形式は独立に選べる。

[既存の原稿管理](../../../crates/reference-runtime/src/services/papers.rs)は文献の順序，引用箇所の区切り，ページ，書誌の比較用情報，書式のバージョンを保存する。文献 ID はライブラリ内の値で，区切りは並びに依存する。異なる文書への貼付けや，別のライブラリで同じ番号を持つ文献を識別する仕組みが別途要る。

[整形処理](../../../crates/reference-citation/src/engine.rs)は引用箇所の列を受け取り，本文引用と文献表を一緒に計算する。既存の [コピー・出力](../../output-styles-ja.md)は静的で，Word 内で引用を移動した後の再整形は行わない。文書内の順序を再取得できれば，番号の振り直しにも同じ整形処理を使える。

## 執筆中に必要な操作

| 利用場面 | 公式資料で確認できる挙動 | Scrinium Bib での判断 |
| --- | --- | --- |
| 引用を挿入する | EndNote の [CWYW コマンド](https://docs.endnote.com/docs/endnote/2025/windows/v1/content/09word/the_cwyw_cmmnds_word-win.htm)は検索と選択済み文献の挿入を扱う | Word から本体の検索画面を開く。選択を取り消した場合は文書を変更しない |
| 特定の箇所だけを編集する | EndNote の [引用編集](https://docs.endnote.com/docs/endnote/2025/windows/v1/content/09word/editing_citations.htm)では接頭辞，接尾辞，引用ページを指定できる。ページの表示はスタイルにも依存する | 同じ文献の別の引用に波及しないよう，ページ等は引用箇所ごと，その中の文献ごとに保持する |
| 複数の引用を見直す | [Zotero Word Plugin](https://www.zotero.org/support/word_processor_plugin_usage) は引用の追加と編集を同じ操作にまとめ，複数文献，ロケーター，文書設定，更新，リンク解除を扱う | 既存の引用上ではその箇所を編集する。書誌の訂正と表示上の調整を区別する |
| 文献表を更新する | EndNote の [Instant Formatting](https://docs.endnote.com/docs/endnote/2025/windows/v1/content/09word/instant_formatting.htm) は引用の挿入時に選択した書式で文献表も更新する | 先に利用者が明示して再照合できるようにする。自動更新の採否は長文書での待ち時間と誤更新の試験後に決める |
| 共同執筆者へ渡す | EndNote の [Traveling Library](https://docs.endnote.com/docs/endnote/2025/windows/v1/content/09word/the_traveling_library.htm) は整形済み引用に書誌を保持する。メモ，抄録，図等は対象外 | 文書に保存する書誌は再整形に必要な公開項目に絞る。私的メモ，添付パス，検索履歴，ライブラリ全体は渡さない |
| 投稿用に仕上げる | EndNote の [フィールド解除](https://docs.endnote.com/docs/endnote/2025/windows/v1/content/09word/removing_field_codes.htm) や Zotero の Unlink Citations では以後の自動更新ができなくなる | 元の編集可能な原稿を残し，提出用の複製で対象の引用だけを固定する。一般の Word フィールドを一括解除しない |

## Word を操作する三つの方式

| 選択肢 | 接続と操作 | 配布と障害の影響 |
| --- | --- | --- |
| Rust 製 COM アドイン | Word がネイティブ DLL を読み込み，起動・接続時に Word の Application を渡す。リボンから操作できる | CLR や VSTO ランタイムへの依存を加えずに済む。ABI の誤りや DLL の停止は Word 自体に影響する |
| C# 製 VSTO アドイン | VSTO ランタイムを介して Word 内で動く。Visual Studio の Office 向け開発支援を使える | [VSTO の構成](https://learn.microsoft.com/en-us/visualstudio/vsto/architecture-of-vsto-add-ins?view=visualstudio)と [.NET Framework](https://learn.microsoft.com/en-us/visualstudio/vsto/getting-started-programming-vsto-add-ins?view=visualstudio)を前提とし，マニフェストと信頼設定を管理する。Rust の境界を安全に保てない場合の代替候補 |
| 外部 EXE から COM Automation | 実行中の Word を外部から取得し，メッセージを処理する専用 STA で操作する。複数の Word があるときは対象の特定が必要 | Word 内の自作 DLL を省ける。外部操作だけでは専用リボンからの呼び出しを提供できない。診断や比較試験に適する |

VSTO も Office の COM アドイン機構を使う。違いは，COM の入口とアドインの起動をどのランタイムが受け持つかにある。アドインのない環境では本体の検索，静的な引用コピー，Quarto 向け出力を引き続き使えるようにする。

### DLL からリボンまで

1. COM は [クラス登録](https://learn.microsoft.com/en-us/windows/win32/com/registering-com-servers)をたどり，[DllGetClassObject](https://learn.microsoft.com/en-us/windows/win32/api/combaseapi/nf-combaseapi-dllgetclassobject) でクラスのファクトリを取得する。[IClassFactory](https://learn.microsoft.com/en-us/windows/win32/api/unknwn/nn-unknwn-iclassfactory) の CreateInstance が要求されたインターフェースを返す。
2. [IDTExtensibility2](https://learn.microsoft.com/en-us/dotnet/api/extensibility.idtextensibility2) は接続，起動完了，切断等を通知する。接続時に受け取った Application を Word 側で管理し，切断時に参照を解放する。同じインスタンスの再接続や初期化途中の切断にも備える。
3. [IRibbonExtensibility](https://learn.microsoft.com/en-us/office/vba/api/office.iribbonextensibility) の GetCustomUI はリボン定義の XML を返す。そこに記した操作名を [IDispatch](https://learn.microsoft.com/en-us/windows/win32/api/oaidl/nn-oaidl-idispatch) で解決し，引数を検査して処理する。XML の生成だけではクリックの動作は確認できない。
4. [DllCanUnloadNow](https://learn.microsoft.com/en-us/windows/win32/api/combaseapi/nf-combaseapi-dllcanunloadnow) にはファクトリ，生存中のオブジェクト，サーバーロック，実行中の処理を反映する。終了中に遅れて届いた本体の応答から Word を操作しない。

### スレッドとプロセスの分担

[Office のスレッドモデル](https://learn.microsoft.com/en-us/visualstudio/vsto/threading-support-in-office?view=visualstudio)ではオブジェクトモデルの呼び出しがメイン STA に直列化される。ダイアログ表示中には呼び出しを拒否され得る。[STA](https://learn.microsoft.com/en-us/windows/win32/com/single-threaded-apartments) ではメッセージの処理中に再入も起こる。

DLL は Word の UI スレッドで必要な状態を取得し，すぐ制御を返す。本体の検索，CSL 処理，通信待ちの間に Word を占有しない。バックグラウンド処理に COM ポインターを渡さない。

本体からの応答は Word の UI スレッドで受け直す。開始時の文書・ウィンドウ・挿入点・周辺の状態と比較し，一致を証明できなければ中止する。文書名やファイルパスだけでは未保存文書や再オープンを識別できない。

通信の候補は同一 PC，同一利用者に限定した名前付きパイプとする。[既定のアクセス権](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights)では読取範囲が広いため，明示的にアクセス制御し，[リモート接続を拒否](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew)する。相手の確認，通信規約のバージョン，操作 ID，長さ，上限時間を検査する。パイプ名だけを信用しない。

### Rust の安全境界

本体，検索，保存，引用モデル，通信の検証，挿入可否の判断は Safe Rust とし，`unsafe_code = "forbid"` を維持する。例外は専用 FFI クレートの ABI 境界に限定する。

[Rust 2024 のエクスポート属性](https://doc.rust-lang.org/edition-guide/rust-2024/unsafe-attributes.html)，COM の呼出規約，生ポインター，仮想関数表，Win32 呼び出しで必要な箇所だけを許可する。各箇所に安全性の根拠を残し，クレート全体での包括的な許可を避ける。

出力先を検査してから初期化する。IUnknown の参照カウント，BSTR と VARIANT の所有権，解放責任，スレッド制約を確認する。COM オブジェクトに独自の `Send` や `Sync` を付与しない。

[FFI と巻き戻し](https://doc.rust-lang.org/nomicon/ffi.html)の制約に従い，失敗を HRESULT に変換する。Rust のパニックを ABI の外へ伝播させない。巻き戻しの捕捉では異常終了設定やメモリ違反を救済できない。正常な切断と失敗経路を別々に試す。

### 配布と導入

[プロセスの相互運用](https://learn.microsoft.com/en-us/windows/win32/winprog64/process-interoperability)に従い，DLL は Word プロセスのアーキテクチャに合わせる。64 ビット版 Windows 上の 32 ビット版 Word に x64 DLL は読み込めない。x64 での検証結果を x86 や ARM64 に適用しない。

配布時の本体 EXE 一つという利点を維持する案は，対応 DLL を埋め込み，有効化時に利用者別・版別のディレクトリへ展開する方法である。使用時には Word が読み込める実ファイルが必要で，DLL の登録，更新，解除を伴う。

利用者単位で COM の ProgID・CLSID・[InprocServer32](https://learn.microsoft.com/en-us/windows/win32/com/inprocserver32) と Word のアドイン登録を分けて管理する。DLL の絶対パス，完全性，配置先の権限を確認する。更新時は Word の終了を待ち，旧版に戻せるようにする。解除時は自製品の登録だけを対象とする。

[管理ポリシーによる読込制限](https://learn.microsoft.com/en-us/troubleshoot/microsoft-365-apps/office-suite-issues/office-add-in-not-loaded)や署名要件を確認する。組織の制限，Word が行った無効化，[保護ビュー](https://learn.microsoft.com/en-us/office/vba/api/word.application.protectedviewwindows)を自動解除しない。起動できない場合は原因と本体単独で使える操作を案内する。

## 文書に残すデータ

### Word 標準の引用

[Word の書誌モデル](https://learn.microsoft.com/en-us/office/vba/word/concepts/working-with-word/working-with-bibliographies)では，文書の資料リストと利用者のマスターリストが別に存在する。対象文書の `Bibliography.Sources` に書誌 XML を登録する。文書ごとに資料の Tag とライブラリ・文献 ID の対応を保ち，既存 Tag が別資料を指していれば上書きしない。

本文の [wdFieldCitation](https://learn.microsoft.com/en-us/office/vba/api/word.wdfieldtype) と文献一覧の `wdFieldBibliography` を使う。引用を消しても資料は残り得るため，[Source.Cited](https://learn.microsoft.com/en-us/office/vba/api/word.source.cited) と実際の引用を照合する。未引用資料を一括削除しない。Word 組込みスタイルと本体の CSL には出力差があり，文献種別や書誌項目にも変換の制約がある。

### 本体の CSL を使う独自形式の候補

[ContentControl.Tag](https://learn.microsoft.com/en-us/office/vba/api/word.contentcontrol.tag) に短い引用箇所 ID を置き，[Document.CustomXMLParts](https://learn.microsoft.com/en-us/office/vba/api/word.document.customxmlparts) に形式のバージョンを記した対応表と公開書誌を保存する案がある。タグに一意性を期待せず，貼付けによる重複，別文書への移動，対応表の欠落，手修正，元に戻す操作を調べる。書誌の取得元を特定できない場合は自動置換しない。

独自形式の表示には本体の整形結果を使える。一方，純正 CWYW の Word 標準引用変換が独自形式を認識する根拠はない。書式を変える操作と文書内の引用形式を変換する操作を分離し，既存の Word，EndNote，Zotero の引用と混在させない。

### 書込みを中止する条件

[Fields.Add](https://learn.microsoft.com/en-us/office/vba/api/word.fields.add) は幅のある範囲を指定すると選択内容を置換する。初期対象を通常本文の挿入点に絞り，文字選択，保護，読取専用，変更履歴，別方式の引用や文献表，判定不能な状態では書き込まない。

文書の [Fields.Count](https://learn.microsoft.com/en-us/office/vba/api/word.fields) と [Revisions.Count](https://learn.microsoft.com/en-us/office/vba/api/word.revisions) は本文だけを数える。脚注，ヘッダー等を含む混在検出には [StoryRanges](https://learn.microsoft.com/en-us/office/vba/api/word.document.storyranges) と [NextStoryRange](https://learn.microsoft.com/en-us/office/vba/api/word.range.nextstoryrange) を使った検査が必要になる。変更記録の[設定](https://learn.microsoft.com/en-us/office/vba/api/word.document.trackrevisions)と未確定の変更の有無も別々に調べる。

途中で応答を失った場合は，資料追加，引用挿入，文献表更新のどこまで完了したかを再確認する。結果が不明な操作を自動で繰り返さない。利用者の文書を自動保存せず，Word を終了しない。

## 参考　EndNote での変換試験（任意）

EndNote 2025 for Windows の [公式変換手順](https://docs.endnote.com/docs/endnote/2025/windows/v1/content/09word/convrting_word_citestoen.htm)は，文書内の資料を移す操作と引用を変換する操作を区別している。[初期実装計画の AT-07](../plans/initial_implementation_plan_ja.md)を行う場合は，架空の文献 A・B で次の点を検証する。Word 標準形式の受入試験とリリースの条件には含めない。

1. 新しい DOCX で A → B → A と引用する。資料 2 件，引用 3 箇所，文献一覧 1 個に 2 件を確認する。再更新，利用者による保存，Word 再起動後も対応が保たれるかを記録する。
2. 「Word 標準 DOCX」を使い，変換試験専用の複製を作る。
3. 複製と空の試験用 EndNote ライブラリで `Export to EndNote → Export Word Citations` を実行する。マスターリスト全体を取り込まない。
4. `Convert Citations and Bibliography → Convert Word Citations to EndNote` を実行する。純正 CWYW で再編集・再整形・スタイル変更し，A と B の区別，著者順，表題，年，誌名，欠落項目，文献一覧の重複，変換元に変更がないことを確認する。

OS，Word のバージョン・ビルド・アーキテクチャ，EndNote と CWYW のバージョンを記録する。EndNote 8，X8，2025 は別々に判定する。変換後は純正 CWYW で管理し，既存の CWYW フィールドの独自生成や双方向同期は保証しない。DLL のビルド成功，Word での読込み，標準引用の編集，純正変換の成功を個別に報告する。
