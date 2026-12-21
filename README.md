# scrinium-bib

Rust で開発するローカル文献管理アプリです。[要求仕様書](docs/rust_reference_manager_requirements_ja.md)では Windows 11 x64 を主対象とし，WSL2 では Linux 版を WSLg 経由で動かす方針です。

[Windows・Linux 配布版の入手と起動方法](docs/distribution-ja.md)に，GitHub Actions のビルド，SHA-256 の確認，cargo-dist による配布手順をまとめました。

「設定」で保存場所を指定すると，自動バックアップが始まります。**PDF 本体は手動の完全バックアップで保護します。** [設定とバックアップの手引き](docs/settings-ja.md)に，ライブラリの移動，設定の移行，復元手順をまとめました。

[文献の移行・検索と PDF 管理](docs/library-guide-ja.md)に，4 形式の取込，標準 71 種の編集，複合検索，引用キーのコピー，PDF の閲覧，バックアップと別の場所への復元手順をまとめました。

文献一覧の「引用・文献表」から，本文引用と参考文献をコピーし，TXT，HTML，RTF で保存できます。[出力スタイルの使い方](docs/output-styles-ja.md)に，書式の比較，CSL の追加と書き出し，既定の設定をまとめました。

画面上部の「スタイルの管理」では，投稿先に合わせて書式を編集できます。[書式の検索と編集](docs/style-editing-ja.md)に，公開カタログ，投稿規定の見本からの検索，誌名辞書，文献タイプごとの項目配置，一括出力と印刷の手順をまとめました。

[競合調査と出力スタイルの実装計画](docs/scrinium-style-plan-ja.md)と[10 万件から選んだ文献の整形時間](docs/style-performance-ja.md)も参照してください。計測はデスクトップ開発環境で `mise run perf:styles` を実行すると再現できます。

[文献管理機能の実装計画](docs/scrinium-plan-ja.md)と[書誌項目・文献タイプの比較](docs/scrinium-metadata-ja.md)に，P1 の拡張と P2 の受入条件をまとめています。

[統合試験と 10 万件の実測結果](docs/library-results-ja.md)に，旧版との比較と Linux での画面試験を掲載しています。

[v0.4.1 の全体レビュー](docs/v0.4.x-review-ja.md)と [v0.4.x の実装計画](docs/v0.4.x-plan-ja.md)に，回帰試験と優先順位をまとめました。[実装結果と再レビュー](docs/v0.4.x-results-ja.md)から，10 万件での再計測と [PDF の拡大表示の比較](docs/v0.4.x-pdf-review-ja.md)を確認できます。

## Linux・WSL2 で開発を始める

x86_64 Linux で Nix の `nix-command` と `flakes` を有効にします。起動スクリプトを実行するには、開発シェルに入る前から Nushell（`nu`）が使える必要があります。

### direnv で自動的に切り替える

シェルで direnv のフックを有効にします。初回はリポジトリのルートで [`.envrc`](.envrc) と [`mise.toml`](mise.toml) を確認し、次のコマンドを順に実行してください。

```sh
direnv allow .
mise trust
mise run setup:hooks
mise run check
```

以降はリポジトリに入ると標準の開発環境が有効になり、外に出ると元の環境に戻ります。Nix の設定や Rust ツールチェーンの変更も自動で読み込みます。

デスクトップ用に切り替えるには、Nushell で次のように実行します。標準に戻すには `hide-env SCRINIUM_SHELL` を実行し、もう一度 `direnv reload` を実行します。

```nu
$env.SCRINIUM_SHELL = "desktop"
direnv reload
```

direnv を使わない場合は `./scripts/dev.nu` で標準シェルを起動できます。

### 開発シェルの起動画面

direnv でプロジェクトに入ったときや `./scripts/dev.nu` で対話シェルを開いたときに，[起動バナー](scripts/welcome.nu) が表示されます。もう一度見るには `mise run welcome` を実行してください。

Rust，Python，Nushell，SQLite のバージョンは起動した環境から取得します。GPUI と wgpu は[描画診断用の Cargo.lock](tools/gpui-probe/Cargo.lock) に記録されたバージョンです。デスクトップ用シェルでは Vulkan ローダーと Wayland クライアントのバージョンも表示します。

### コミット前の検査

`mise run setup:hooks` は、このリポジトリの Git フック用ディレクトリに [`prepare-commit-msg`](scripts/git-hooks/prepare-commit-msg) をコピーします。クローンしたときとフックを更新したときに実行してください。`core.hooksPath` が設定済みの場合や、同名の独自フックがある場合は上書きせず停止します。

- フックは `main` への直接コミットを拒否します。ローカルでマージコミットを作成する場合は例外です。
- 通常のコミットとマージコミットの作成前に，未ステージの変更を含む作業ツリーで `mise run QA` を実行します。検査に失敗したら修正してから再度コミットしてください。
- `prepare-commit-msg` は `--no-verify` 指定時にも動作します。リモートの `main` への直接 push は GitHub のブランチ保護で禁止しています。

### プルリクエストを作成する

変更を作業ブランチにコミットし，`main` への反映はプルリクエスト（PR）を通してください。開発シェルには GitHub CLI が含まれます。初回は `gh auth status` で認証状態を確認し，必要に応じて `gh auth login` を実行します。

```nu
mise run PR
```

1. 作成元を検索して選びます。ローカルとリモートで内容が異なる場合は `topic` と `origin/topic` を区別します。`main` は作成元に選べません。
2. マージ先を選びます。先頭は `origin/main` です。新規コミットがない場合や，同じ組み合わせの PR が開いている場合はここで終了します。
3. [作成タスク](scripts/create_pr.nu)が選択したコミットを一時作業ツリーに展開し，そのブランチの `mise run QA-full` を実行します。未コミットの変更は検査や提出の対象外です。リモート版を選んだ場合は，そのコードをローカルで実行してよいか確認します。信頼できるブランチを選んでください。
4. コミット履歴から生成した下書きを確認します。Enter または `y` で Git のエディターを開き，1 行目にタイトル，次の行から本文を記入してください。`n` で編集を省略できます。
5. 最後の確認で `y` を入力すると，必要な場合だけ作成元のコミットを push し，PR の URL を表示します。Enter で取り消せます。検査中にリモートのブランチが更新された場合は，差分を確認してから再実行してください。

`mise run test:PR` で一時リポジトリを使った動作確認ができます。GitHub に PR は送信しません。

### SHA-256 形式の Git リポジトリでの起動

引数なしの `nix develop` は [ローカルの Git リポジトリを自動検出します](https://nix.dev/manual/nix/2.33/command-ref/new-cli/nix3-flake.html#path-like-syntax)。このリポジトリでは、Determinate Nix 3.17.0（Nix 2.33.3）が `flake.nix` の評価前に `unknown object format 'sha256'` で停止します。Git で追跡済みのファイルでも発生します。

[`./scripts/dev.nu`](scripts/dev.nu) は flake の評価に必要な設定とスクリプトだけを一時ディレクトリにコピーし、`path:` を指定して Nix を起動します。作業場所はリポジトリのルートのままです。Git の設定変更や履歴変換は不要です。

direnv も同じスクリプトで作った flake を使います。nix-direnv があれば、設定が変わるまでキャッシュを再利用できます。`nix develop path:.` は `.git`、ビルド成果物、未追跡ファイルも Nix ストアに取り込み得るため、実データはリポジトリの外に置いてください。

### 標準シェルでの作業

本体のワークスペースには，外部依存のない `reference-domain`，登録・一覧取得・検索を扱う `reference-application`，文献ファイルを解析する `reference-import`，SQLite を同梱する `reference-storage`，合成データで性能を測る `reference-cli` があります。テストの実行に画面，GPU，Office は不要です。Rust のバージョンとコンポーネントは Nix と Windows の rustup で [rust-toolchain.toml](rust-toolchain.toml) を共有します。

Nix の標準シェルとデスクトップ用シェルには `cargo-nextest` が入っています。`mise run test` では本体の単体テストと結合テストを nextest で，ドキュメントテストを Cargo で実行します。

```sh
cargo nextest run --locked --workspace
cargo test --locked --workspace --doc
```

[本体](Cargo.toml)と[デスクトップ](tools/gpui-probe/Cargo.toml)では，テストを含めて `unsafe` をビルド時に禁止します。Clippy では `unwrap()`，`expect()`，`panic!()`，`unreachable!()` も禁止します。いずれも `forbid` に設定しているため，`#[allow(...)]` で解除できません。本体にクレートを追加するときは，その `Cargo.toml` の `[lints]` に `workspace = true` を指定します。

| コマンド | 用途 |
| --- | --- |
| `mise run` | タスクを選択。非対話時は一覧を表示 |
| `mise run setup` | Rust，cargo-nextest，Python を確認し，メモリ上の SQLite FTS5 で日本語の trigram 検索を試す |
| `mise run lint:yomiyasu` | 日本語の表現と Markdown の書式を検査 |
| `mise run check` | 環境確認、整形検査、Clippy、Mille、設定の検査、本体のテストと依存ポリシーの確認 |
| `cargo nextest run --locked -p reference-storage --test registration` | 一時ファイルを使って文献の登録，保存，復元を検査 |
| `cargo nextest run --locked -p reference-storage --test search` | 9 項目の検索，並べ替え，ページ分割，索引再構築を検査 |
| `mise run perf:library` | [合成文献 10 万件で検索と一覧取得を計測](docs/library-results-ja.md)。一時ファイルを使い，各条件を 30 回ずつ実行 |
| `mise run QA-full`（旧名 `QA-ci` も使用可） | `check` と `deny` を実行。本体の依存ポリシーと `audit` による RustSec 勧告・公開撤回の検査を含む。ネットワークが必要 |
| `mise run fmt` | Rust、Nushell、TOML、YAML、Nix を整形 |
| `mise run build` | 本体のワークスペースをホスト向けにリリースビルド |
| `./scripts/dev.nu check` | ディスプレイを使わず、Nix 内でツール、SQLite、描画ライブラリ、日本語フォント、WSL 用ドライバー定義を検査 |

### Linux と Windows の x64 版をビルドする

Linux または WSL2 の標準シェルで次のタスクを実行すると，Nix の `cross` シェルに切り替えてリリースビルドを行います。初回はツールチェーンの取得にネットワーク接続が必要です。繰り返しビルドするときは，先に `./scripts/dev.nu cross` でシェルを開いておくと，毎回の切り替えを省けます。

| コマンド | 実行ファイル |
| --- | --- |
| `mise run build:linux` | `target/x86_64-unknown-linux-musl/release/reference-cli` |
| `mise run build:windows` | `target/x86_64-pc-windows-gnu/release/reference-cli.exe` |
| `mise run library:build:linux` | `tools/gpui-probe/target/x86_64-unknown-linux-gnu/release/scrinium-bib` |
| `mise run library:build:windows` | `tools/gpui-probe/target/x86_64-pc-windows-gnu/release/scrinium-bib.exe` |

**デスクトップ版の配布時は実行ファイルと同じ場所に `pdfium/` フォルダーを丸ごと置いてください。** GUI のビルドでは [PDFium 8179](https://github.com/bblanchon/pdfium-binaries/releases/tag/chromium%2F8179) のライブラリと再配布用のライセンスを同梱します。[取得スクリプト](scripts/pdfium.nu)はアーカイブ，本体，ライセンスなどのハッシュを検証します。あらかじめ `pdfium-linux-x64.tgz` と `pdfium-win-x64.tgz` を入れたディレクトリを環境変数 `SCRINIUM_PDFIUM_ARCHIVE_DIR` に指定すると，PDFium をオフラインで配置できます。起動後の閲覧にダウンロードは不要です。

Linux 版のリンカーは [mold](https://github.com/rui314/mold#verify-that-you-are-using-mold) です。CLI は musl と SQLite を含めて完全静的リンクにし，`readelf` で動的ローダーと共有ライブラリへの依存がないことを確認します。

上表の開発向け Linux GUI は GPUI が実行時に描画ライブラリを読み込むため，glibc などを動的にリンクします。実行には Nix ストア内の動的ローダーと共有ライブラリが必要です。ビルドした環境で `./scripts/dev.nu desktop` を開き，表の実行ファイルを起動してください。

[配布用の `mise run dist:linux`](docs/distribution-ja.md) はシステムのローダーを使い，Nix ストアへの実行時依存がないことを検査します。Windows 向けの ZIP は `mise run dist:windows` で作成できます。

Windows 版は [mold が Windows の実行形式に対応していない](https://github.com/rui314/mold/discussions/1469)ため，MinGW-w64 を使います。SQLite と MinGW のランタイムは静的にリンクします。`msvcrt.dll` など Windows 標準の DLL は必要です。ビルド後に `objdump` で直接参照する DLL を調べ，[許可したシステム DLL](scripts/build.nu) 以外を検出するとタスクは失敗します。GUI 用の Direct3D 11 シェーダーは，GPUI に付属するソースから `vkd3d-compiler` で生成します。

### yomiyasu で文書を検査する

標準シェルとデスクトップ用シェルのどちらでも Nix の Python 3（`python`，`python3`）が使えます。`mise run QA` とコミット前のフックは [同梱の yomiyasu リンター](.agents/skills/yomiyasu/scripts/yomiyasu_lint.py) で文書を検査します。

| コマンド | 用途 |
| --- | --- |
| `mise run yomiyasu` | `mise run lint:yomiyasu` の短縮形。ファイルごとに指摘の件数を表示 |
| `mise run yomiyasu -- --list` | 検査対象のファイルだけを一覧表示 |
| `mise run yomiyasu -- --details` | 警告や参考情報を含む指摘を行番号付きで表示 |

対象の拡張子と除外パターンは [`scripts/yomiyasu.toml`](scripts/yomiyasu.toml) の `extensions` と `exclude` で変更できます。初期設定では `.md`，`.markdown`，`.txt` を対象とし，エージェントのスキル，`target` などの生成物，`local` を除外します。隠しファイルと隠しディレクトリは検索せず，シンボリックリンクもたどりません。

たとえば `exclude` に `"export"` を追加すると，どの階層でも同名のディレクトリを除外できます。`docs/export` 以下だけを除くには `"docs/export/**"` を指定してください。

初期設定の `fail_on = "error"` では警告だけなら QA は成功します。警告でも QA を失敗させるには `fail_on = "warn"` に変更してください。

## 文献の登録・検索・編集・分類・復元を試す

第 1～7 版の DB は，初回起動時に同じフォルダーへ復旧用コピーを保存してから第 8 版へ移行します。事前に[移行と復旧の手順](docs/library-guide-ja.md)を確認し，コピーと索引のための空き容量を確保してください。

Linux または WSLg のデスクトップ用シェルで次を実行します。初回ビルドには依存の取得が必要です。

```sh
./scripts/dev.nu desktop
mise run library
```

初回はライブラリを新規作成するか，既存のファイルを開きます。旧版の `local/scrinium.sqlite3` があれば，そのまま引き継ぎます。表題を入力し，「登録する」を押すと，空欄の引用キーを自動生成します。[試験用ファイルの指定と Windows の起動手順](docs/p1_library_ja.md)も参照してください。

一覧では全件を連続スクロールできます。「順位」に番号を入力して Enter を押すとその位置に移動します。ページ単位にも切り替えられます。行を選ぶと右に保存済みの文献詳細が表示されます。「編集」または F2 で訂正し，Ctrl+S で保存できます。Ctrl+C で引用キー，Ctrl+Shift+C で引用の形式をコピーできます。

右パネルの左端をドラッグすると幅を調整できます。著者や所属は見出しから折りたためます。詳細パネルの「PDF を追加」で添付し，「閲覧」で開いてページ上の文字をドラッグすると，Ctrl+C で選択範囲をコピーできます。詳しい操作は[文献の移行・検索と PDF 管理](docs/library-guide-ja.md)を参照してください。

[タグとコレクション](docs/p1_labels_ja.md)は左側の各見出しの「＋」から作成できます。文献にチェックを入れ，分類名の横の「＋」で追加，「－」で解除します。画面が狭い場合は上部のボタンで分類と登録・詳細を切り替えます。

チェックした文献は「ごみ箱へ移動」で一覧から外せます。左側の[ごみ箱](docs/p1_trash_ja.md)で「元に戻す」を押すと，元の引用キーと分類を保ったまま復元できます。完全削除は確認後に実行し，削除した文献の引用キーは再利用できません。

デスクトップ用シェルの `mise run library:check` は画面のテスト，Clippy，依存監査を実行します。テストだけを実行する場合は次のコマンドを使います。

```sh
cargo nextest run --locked --manifest-path tools/gpui-probe/Cargo.toml --features library --bin scrinium-bib
```

## WSLg・Linux で描画を試す

WSL2 では Windows 側の GPU ドライバーと WSLg を用意します。[Microsoft の WSLg 手順](https://learn.microsoft.com/ja-jp/windows/wsl/tutorials/gui-apps) と [GPUI の Linux 向け手順](https://gpui.rs/docs/platforms/linux/) を参照してください。direnv でデスクトップ用の環境を有効にしている場合は、次の 1 行目を省略できます。

```sh
./scripts/dev.nu desktop
mise run setup:desktop
mise run gpu:gpui
```

[診断プログラム](tools/gpui-probe) は独立した Cargo ワークスペースです。初回は依存を取得してビルドします。メモリが足りない場合は `CARGO_BUILD_JOBS=4 mise run gpu:gpui` で並列数を抑えられます。起動後は日本語を含む小さなウィンドウを約 1 秒表示し、端末に GPUI が選んだデバイスを出力します。`software = true` は CPU 描画です。デバイス情報を取得できない場合は GPU 利用を未確認とします。

| 切り分けたいこと | コマンド |
| --- | --- |
| Vulkan に見える GPU と CPU | `mise run gpu:info` |
| Wayland の EGL と Vulkan 10 フレーム | `mise run gpu:wayland` |
| X11 の GLX と Vulkan 10 フレーム | `mise run gpu:x11` |
| GPUI を Wayland または X11 に限定 | `env -u DISPLAY mise run gpu:gpui` または `env -u WAYLAND_DISPLAY mise run gpu:gpui` |
| 診断プログラムの Clippy、RustSec、依存元 | `mise run gpu:check` |

デスクトップ用シェルは BIZ UD ゴシックを Fontconfig に追加します。WSL の Direct3D 12 ライブラリがあるときは Nix の Mesa を接続します。Vulkan のドライバー指定がなければ Dozen と CPU 描画用の Lavapipe を候補にします。Dozen は試験用で、Vulkan 準拠の保証はありません。実際に選ばれたデバイスは各プログラムの出力で確認してください。

## Windows 11 x64 で確認する

[GPUI の Windows 向け手順](https://gpui.rs/docs/platforms/windows/) に沿って MSVC の C++ デスクトップ開発ツール、Windows SDK、rustup を用意します。Developer PowerShell で `rustc -vV` の host が `x86_64-pc-windows-msvc` であることを確認します。

`cargo-nextest` が未導入の場合は `cargo install --locked cargo-nextest` でインストールします。次の 1 行目でバージョンを確認してから，本体の検査と描画診断を実行します。

```powershell
cargo nextest --version
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo nextest run --locked --workspace
cargo test --locked --workspace --doc
cargo run --locked --manifest-path tools/gpui-probe/Cargo.toml
```

Windows ネイティブでの GPU・IME・Word COM・EndNote の確認は別途行います。WSL2 での描画結果と未検証項目は[開発環境の検証記録](docs/environment.md)にまとめています。
