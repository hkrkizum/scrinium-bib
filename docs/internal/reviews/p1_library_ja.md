# P1 文献登録画面の試験記録

[初回の実装計画](../plans/initial_implementation_plan_ja.md)の手順 5 では，[文献登録](p1_registration_ja.md)と[検索](p1_search_ja.md)を GPUI の画面から呼び出す。試験には[合成文献 A～C](../../../tests/fixtures/references.json)と新しい SQLite ファイルを使う。

## 起動と保存先

Linux と WSLg では，リポジトリのルートでデスクトップ用シェルを開く。初回ビルドと依存監査にはネットワーク接続が必要になる。

```sh
./scripts/dev.nu desktop
mise run library:check
mise run library
```

`mise run library` は通常，前回のライブラリを開く。初回は旧版の `local/scrinium.sqlite3` があれば引き継ぎ，なければ選択画面で開くか新規作成する。[保存場所や起動方法の設定](../../settings-ja.md)も参照。起動時に試験データは投入しない。描画診断だけを行う `mise run gpu:gpui` は従来どおり約 1 秒で終了する。

第 1～7 版のファイルを初めて開くと，復旧用コピーを保存してから第 8 版に移行する。詳細は[移行・検索と PDF 管理](../../library-guide-ja.md)にまとめた。

別のファイルを使う場合は，次のように保存先を指定する。試験用には未使用のファイル名を選ぶ。ビルド後は外部ネットワークを遮断してから実行できる。

```sh
mise run library:build
crates/scrinium-bib/target/debug/scrinium-bib ./p1-test.sqlite3
```

## 操作

1. 「文献を登録」で種類を選び，表題を入力する。引用キーを空欄にすると自動生成する。出版年，著者，掲載誌・収録書，DOI，PMID，抄録は省略できる。「著者を追加」で個人と団体を混在させ，矢印で並べ替えられる。
2. 「登録する」を押す。引用キーが重複したら，入力欄に残った値を修正してもう一度押す。登録欄で Enter を押しても保存しない。
3. 検索欄の左で[検索対象](p1_search_ja.md)を選ぶ。表題，著者，掲載誌，抄録，タグは部分一致，出版年，DOI，PMID，引用キーは完全一致で検索する。検索語を入力して「検索」または Enter で確定する。項目を切り替えると同じ語で再検索する。検索語を消すと選択中の範囲の全件に戻る。
4. 連続表示では「順位」を入力し，Enter または「移動」で目的の文献に移動する。ページ表示にも切り替えられる。
5. ウィンドウを閉じ，同じファイルを開き直して，件数と検索結果を照合する。

登録順，出版年順，表題順を切り替えると先頭ページに戻る。選択は文献の内部 ID で保持する。移動先のページに選択した文献があれば，その行までスクロールする。行のチェック欄では一括操作の対象を選ぶ。表示範囲から外れた文献のチェックは解除する。

登録した文献は一覧で選び，「文献詳細」の「編集」から入力欄を開ける。操作方法と試験結果は[書誌編集](p1_edit_ja.md)，[タグ・コレクション](p1_labels_ja.md)，[ごみ箱と復元](p1_trash_ja.md)にまとめた。

[画面](../../../crates/scrinium-bib/src/ui/mod.rs)は入力を検証し，[専用スレッド](../../../crates/reference-runtime/src/services/worker.rs)に処理を依頼する。取込と添付操作は個別の接続を使う。[一覧](../../../crates/scrinium-bib/src/ui/view.rs)は検索結果の ID と可視範囲の行を分けて取得する。保存中は二重登録を防ぎ，検索中の入力は保存完了後も保持する。

## 試験環境

Debian 13 x86_64，Rust 1.100.1，GPUI 0.3.0，GPUI Kit 1.0.0，rusqlite 0.44.0。バージョンは専用のロックファイル（現在は[共通の Cargo.lock](../../../Cargo.lock)に統合）に固定した。

## 自動テスト

`mise run QA-full` は本体のテストと静的検査，依存監査を実行する。画面用の独立したワークスペースは `mise run library:check` でテスト，Clippy，RustSec と依存元の検査を行う。以下は手順 5 で確認した範囲である。

| 要件 ID | 試験 ID と証跡 | 操作と期待値 | 実測値 | 判定 |
| --- | --- | --- | --- | --- |
| LIB-01 | [FORM-01・02](../../../crates/scrinium-bib/src/domain/form.rs) | 未入力や不正な年を拒否し，個人と団体を区別する | 2 件合格。年の省略，原題，掲載誌，DOI も照合 | 合格 |
| LIB-01，DATA-01 | [WORKER-01・02](../../../crates/reference-runtime/src/services/worker.rs) | 重複・不正キーの後も検索でき，終了時の登録が残る | 再起動後も同じ ID を取得。画面を閉じた場合も受け付けた 2 件を保存 | 合格 |
| FIND-01・02 | [WORKER-03](../../../crates/reference-runtime/src/services/worker.rs) | キー欄を空にして 2 件目だけを取得する | 2 件目のキーは `second`，総件数は 2 件 | 合格 |
| PRIV-01 | [WORKER-04](../../../crates/reference-runtime/src/services/worker.rs) | ディレクトリを保存先に指定し，パスを返さずに失敗を通知する | `OpenFailed` を受信。以降の登録を拒否 | 合格 |

依存監査では，描画診断と同じく保守終了を警告として扱った。間接依存の `paste`，`ttf-parser`，`zvariant`，`zbus_names`，`zvariant_derive` に警告が残る。GPUI と GPUI Kit を更新する際に改めて確認する。

## Linux での画面試験

ビルド後に `bwrap --unshare-net` でネットワークを分離した。通信先への経路はなく，ネットワークインターフェースはループバックだけだった。Xvfb の X11 画面（1440 × 960）で，Mesa 26.3.1 の llvmpipe を使って開発用ビルドを実行した。日本語はクリップボードから貼り付け，クリックとキー入力には xdotool を使った。

| 要件 ID | 試験 ID | 操作と期待値 | 実測値と証跡 | 判定 |
| --- | --- | --- | --- | --- |
| LIB-01，UI-02 の一部 | GUI-01 | A～C を順に登録する。Enter で保存せず，B に A のキーを指定した場合は入力を残す | 登録欄の Enter では件数不変。重複時は 1 件のまま。キー修正後に B，続いて C を登録し，一覧に 3 件 | 合格 |
| LIB-01，DATA-01 | GUI-02 | 終了後に同じファイルを開く。書誌と ID が変わらないことを照合する | `works` と `authors` が合成文献 3 件と一致。ID は順に 1，2，3。再起動前後の SQLite の `.dump` 出力は各 1,374 バイトで一致 | 合格 |
| FIND-01，AT-03 の一部 | GUI-03 | 再起動の前後に短語と記号入りの語を検索する | いずれも `うつ` は A のみ，`κ`，`ｐｈｑ-9`，`HAM-D` は B のみ。原題を表示 | 合格 |
| FIND-01 | GUI-04 | 引用キーを完全一致で検索してから入力を消す | 前後とも `study2024b` は B のみ，`study2024` は 0 件。入力を消すと 3 件に戻った | 合格 |
| UI-01，AT-09 の一部 | GUI-05 | B を選択し出版年順に変更する。別ファイルに合成文献を追加してページを往復する | 順序は C，A，B。選択は B のまま。51 件のファイルでは 1～50 件目，51 件目，1～50 件目を順に表示 | 合格 |
| PRIV-01，AT-10 の一部 | GUI-06 | 外部接続なしで登録と再検索を行い，保存先が開けない場合も出力を調べる | GUI-01～05 を完了。存在しない親ディレクトリを指定すると画面にエラーを表示。実行ファイルの標準出力・標準エラーは合わせて 0 バイト | 合格 |

保存内容を調べる場合は，試験ファイルだけを対象に次の SQL で書誌と著者を取得する。再起動前後の出力と合成文献を照合する。

```sql
SELECT w.id, w.citation_key, w.kind, w.title, w.year, w.container_title, w.doi,
       d.pmid, d.abstract_text, a.position, a.family, a.given_name, a.organization
FROM works AS w
LEFT JOIN work_details AS d ON d.work_id = w.id
LEFT JOIN authors AS a ON a.work_id = w.id
ORDER BY w.id, a.position;
```

## Windows 11 x64 での再現手順

[Windows の開発環境](../../development-ja.md#windows-11-x64-で確認する)に `cargo-nextest` を用意し，Developer PowerShell で次を実行する。

```powershell
cargo nextest --version
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo nextest run --locked --workspace
cargo test --locked --workspace --doc
$manifest = "crates/scrinium-bib/Cargo.toml"
cargo fmt --manifest-path $manifest -- --check
cargo nextest run --locked --manifest-path $manifest --features library --bin scrinium-bib
cargo clippy --locked --manifest-path $manifest --features library --bin scrinium-bib --tests -- -D warnings
cargo build --locked --manifest-path $manifest --features library --bin scrinium-bib
$db = Join-Path $env:TEMP ("scrinium-" + [guid]::NewGuid() + ".sqlite3")
```

外部ネットワークを遮断し，次のコマンドで起動する。再起動時は同じ PowerShell で同じ `$db` を使う。

```powershell
.\crates\scrinium-bib\target\debug\scrinium-bib.exe $db
```

上記の操作に加えて，表示倍率 100% と 150% で IME の変換確定，取消，連続入力を試す。変換確定の Enter で登録件数が増えないことを確認する。[10 万件での検証](p1_performance_ja.md)は Linux で実施した。Windows 実機の入力と描画性能，AT-10 のうち PDF，Word，ファイル出力は未実施。
