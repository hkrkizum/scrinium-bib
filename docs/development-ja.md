# Scrinium Bib 開発者マニュアル

[マニュアル一覧](README.md) · [配布物の検証とリリース](distribution-ja.md#開発環境で検証する) · [設計と試験の記録](internal/README.md)

文献管理のロジックと GUI は別々の Cargo ワークスペースで管理しています。ロジックの変更は標準シェルで検査できます。アプリを起動する場合はデスクトップ用シェルを使ってください。

## Linux・WSL2 で開発を始める

x86_64 Linux で Nix の `nix-command` と `flakes` を有効にします。起動スクリプトを実行するには，開発シェルに入る前から Nushell（`nu`）が使える必要があります。

### 手動でシェルを開く

リポジトリを取得し，[`mise.toml`](../mise.toml) と [起動スクリプト](../scripts/dev.nu) の内容を確認してから，次のように初期設定を行います。自分のフォークを使う場合は URL を置き換えてください。

```sh
git clone https://github.com/hkrkizum/scrinium-bib.git
cd scrinium-bib
./scripts/dev.nu desktop
mise trust
mise run setup:hooks
mise run check
```

標準シェルに入るには，`./scripts/dev.nu desktop` の代わりに `./scripts/dev.nu` を使います。最初のビルドや監査にはインターネット接続が必要です。

### direnv で自動的に切り替える

シェルで direnv のフックを有効にします。初回はリポジトリのルートで [`.envrc`](../.envrc) と [`mise.toml`](../mise.toml) を確認し，次のコマンドを順に実行してください。

```sh
direnv allow .
mise trust
mise run setup:hooks
mise run check
```

以降はリポジトリに入ると標準の開発環境が有効になり，外に出ると元の環境に戻ります。Nix の設定や Rust ツールチェーンの変更も自動で読み込みます。

デスクトップ用に切り替えるには，Nushell で次のように実行します。標準に戻すには `hide-env SCRINIUM_SHELL` を実行し，もう一度 `direnv reload` を実行します。

```nu
$env.SCRINIUM_SHELL = "desktop"
direnv reload
```

### 開発シェルの起動画面

direnv でプロジェクトに入ったときや `./scripts/dev.nu` で対話シェルを開いたときに，[起動バナー](../scripts/welcome.nu) が表示されます。もう一度見るには `mise run welcome` を実行してください。

Rust，Python，Nushell，SQLite のバージョンは起動した環境から取得します。GPUI と wgpu は[描画診断用の Cargo.lock](../tools/gpui-probe/Cargo.lock) に記録されたバージョンです。デスクトップ用シェルでは Vulkan ローダーと Wayland クライアントのバージョンも表示します。

### SHA-256 形式の Git リポジトリでの起動

引数なしの `nix develop` は [ローカルの Git リポジトリを自動検出します](https://nix.dev/manual/nix/2.33/command-ref/new-cli/nix3-flake.html#path-like-syntax)。このリポジトリでは，Determinate Nix 3.17.0（Nix 2.33.3）が `flake.nix` の評価前に `unknown object format 'sha256'` で停止します。Git で追跡済みのファイルでも発生します。

[`./scripts/dev.nu`](../scripts/dev.nu) は flake の評価に必要な設定とスクリプトだけを一時ディレクトリにコピーし，`path:` を指定して Nix を起動します。作業場所はリポジトリのルートのままです。Git の設定変更や履歴変換は不要です。

direnv も同じスクリプトで作った flake を使います。nix-direnv があれば，設定が変わるまでキャッシュを再利用できます。`nix develop path:.` は `.git`，ビルド成果物，未追跡ファイルも Nix ストアに取り込み得るため，実データはリポジトリの外に置いてください。

## 変更を提出する

[開発規約](../AGENTS.md) に沿って作業ブランチを作成し，先に失敗するテストか再現手順を用意します。修正後は `mise run QA-full` を実行し，GUI の変更には [デスクトップ版の検査](#デスクトップ版を起動して検査する) も行います。テストデータには架空の文献を使ってください。

### コミット前の検査

`mise run setup:hooks` は，このリポジトリの Git フック用ディレクトリに [`prepare-commit-msg`](../scripts/git-hooks/prepare-commit-msg) をコピーします。クローンしたときとフックを更新したときに実行してください。`core.hooksPath` が設定済みの場合や，同名の独自フックがある場合は上書きせず停止します。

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
3. [作成タスク](../scripts/create_pr.nu)が選択したコミットを一時作業ツリーに展開し，そのブランチの `mise run QA-full` を実行します。未コミットの変更は検査や提出の対象外です。リモート版を選んだ場合は，そのコードをローカルで実行してよいか確認します。信頼できるブランチを選んでください。
4. コミット履歴から生成した下書きを確認します。Enter または `y` で Git のエディターを開き，1 行目にタイトル，次の行から本文を記入してください。`n` で編集を省略できます。
5. 最後の確認で `y` を入力すると，必要な場合だけ作成元のコミットを push し，PR の URL を表示します。Enter で取り消せます。検査中にリモートのブランチが更新された場合は，差分を確認してから再実行してください。

`mise run test:PR` で一時リポジトリを使った動作確認ができます。GitHub に PR は送信しません。

## 本体の構成とテスト

本体のワークスペースには，外部依存のない `reference-domain`，登録・一覧取得・検索を扱う `reference-application`，文献ファイルを解析する `reference-import`，引用と文献表を整形する `reference-citation`，SQLite を同梱する `reference-storage`，Word の文書と引用操作を照合する `reference-word`，保存済みの原稿を処理する `reference-word-docx`，合成データで性能を測る `reference-cli` があります。テストの実行に画面，GPU，Office は不要です。Rust のバージョンとコンポーネントは Nix と Windows の rustup で [rust-toolchain.toml](../rust-toolchain.toml) を共有します。

Nix の標準シェルとデスクトップ用シェルには `cargo-nextest` が入っています。`mise run test` では本体の単体テストと結合テストを nextest で，ドキュメントテストを Cargo で実行します。

PDF ビューアの描画と文字抽出は独立したワークスペース [`reference-pdf`](../crates/reference-pdf/Cargo.toml) で扱います。デスクトップ版はこのクレートを通して Hayro を使います。本体のテストや `reference-cli` のビルドには PDF 関連の依存を含めません。

```sh
cargo nextest run --locked --workspace
cargo test --locked --workspace --doc
```

[本体](../Cargo.toml)，[デスクトップ](../tools/gpui-probe/Cargo.toml)，[`reference-pdf`](../crates/reference-pdf/Cargo.toml) では，テストを含めて `unsafe` をビルド時に禁止します。Clippy では `unwrap()`，`expect()`，`panic!()`，`unreachable!()` も禁止します。いずれも `forbid` に設定しているため，`#[allow(...)]` で解除できません。本体にクレートを追加するときは，その `Cargo.toml` の `[lints]` に `workspace = true` を指定します。

| コマンド | 用途 |
| --- | --- |
| `mise run` | タスクを選択。非対話時は一覧を表示 |
| `mise run setup` | Rust，cargo-nextest，Python を確認し，メモリ上の SQLite FTS5 で日本語の trigram 検索を試す |
| `mise run lint:yomiyasu` | 日本語の表現と Markdown の書式を検査 |
| `mise run QA` | コードの整形と静的検査を実行 |
| `mise run check` | 環境確認，整形検査，Clippy，Mille，設定の検査，本体のテストと依存ポリシーの確認 |
| `cargo nextest run --locked -p reference-storage --test registration` | 一時ファイルを使って文献の登録，保存，復元を検査 |
| `cargo nextest run --locked -p reference-storage --test search` | 9 項目の検索，並べ替え，ページ分割，索引再構築を検査 |
| `mise run perf:library` | [合成文献 10 万件で検索と一覧取得を計測](internal/library-results-ja.md)。一時ファイルを使い，各条件を 30 回ずつ実行 |
| `mise run perf:styles` | デスクトップ用シェルで[引用と文献表の整形時間](internal/style-performance-ja.md)を計測 |
| `mise run QA-full`（旧名 `QA-ci` も使用可） | `check` と `deny` を実行。本体の依存ポリシーと `audit` による RustSec 勧告・公開撤回の検査を含む。ネットワークが必要 |
| `mise run fmt` | Rust，Nushell，TOML，YAML，Nix を整形 |
| `mise run build` | 本体のワークスペースをホスト向けにリリースビルド |
| `./scripts/dev.nu check` | ディスプレイを使わず，Nix 内でツール，SQLite，描画ライブラリ，日本語フォント，WSL 用ドライバー定義を検査 |

### yomiyasu で文書を検査する

標準シェルとデスクトップ用シェルのどちらでも Nix の Python 3（`python`，`python3`）が使えます。`mise run QA` とコミット前のフックは [同梱の yomiyasu リンター](../.agents/skills/yomiyasu/scripts/yomiyasu_lint.py) で文書を検査します。

| コマンド | 用途 |
| --- | --- |
| `mise run yomiyasu` | `mise run lint:yomiyasu` の短縮形。ファイルごとに指摘の件数を表示 |
| `mise run yomiyasu -- --list` | 検査対象のファイルだけを一覧表示 |
| `mise run yomiyasu -- --details` | 警告や参考情報を含む指摘を行番号付きで表示 |

対象の拡張子と除外パターンは [`scripts/yomiyasu.toml`](../scripts/yomiyasu.toml) の `extensions` と `exclude` で変更できます。初期設定では `.md`，`.markdown`，`.txt` を対象とし，エージェントのスキル，`target` などの生成物，`local` を除外します。隠しファイルと隠しディレクトリは検索せず，シンボリックリンクもたどりません。

たとえば `exclude` に `"export"` を追加すると，どの階層でも同名のディレクトリを除外できます。`docs/export` 以下だけを除くには `"docs/export/**"` を指定してください。

初期設定の `fail_on = "error"` では警告だけなら QA は成功します。警告でも QA を失敗させるには `fail_on = "warn"` に変更してください。

## デスクトップ版を起動して検査する

Linux または WSLg で `./scripts/dev.nu desktop` を開き，`mise run library` で起動します。通常の起動先は前回のライブラリです。初回に旧版の `local/scrinium.sqlite3` があれば，自動で移行します。

普段のデータと設定に影響を与えずに試すには，デスクトップ用シェルで次のコマンドを使ってください。

```nu
mise run library:build
let sample = mktemp --directory
with-env { SCRINIUM_CONFIG_DIR: ($sample | path join config) } {
    tools/gpui-probe/target/debug/scrinium-bib ($sample | path join library.sqlite3)
}
```

[操作ガイド](library-guide-ja.md) の手順で文献を登録し，同じファイルを開き直して検索結果を確認します。試験中のファイルは一時ディレクトリに残ります。

デスクトップ用シェルの `mise run library:check` は PDF と GUI の Rust テスト，Clippy，依存監査を実行します。`reference-pdf` の描画，文字選択，検索のテストと Clippy だけを実行するには `mise run pdf:check` を使います。GUI の Rust テストだけを実行する場合は次のコマンドを使います。

```sh
cargo nextest run --locked --manifest-path tools/gpui-probe/Cargo.toml --features library --bin scrinium-bib
```

### 実際のウィンドウで一連の操作を検査する

`./scripts/dev.nu desktop` のシェルで `mise run library:e2e` を実行してください。GitHub Actions の Build でも同じ検査を行います。テストはアプリをビルドし，Linux の仮想画面（Xvfb）とソフトウェア描画（Lavapipe）を使って起動します。普段のライブラリ，設定，クリップボードは使いません。

| シナリオ | 確認すること |
| --- | --- |
| [登録と検索](../tests/test_library_e2e.py) | 架空の文献を 2 件登録し，アプリを終了します。再起動後にそれぞれの表題で検索し，コピーした引用キーと照合します。 |
| [保存ビュー](../tests/test_views_e2e.py) | 表題列の幅変更と並べ替えを区別し，逆順と Ctrl+0 を試します。PDF 条件と並び順を保存して再起動後の結果を確かめます。 |
| [文献詳細の出力](../tests/test_output_e2e.py) | NLM と APA の本文引用と参考文献をコピーして照合します。行を続けて選んだときの表示と右クリックでのタブ切り替えも確認します。 |
| [サイドバー](../tests/test_sidebar_e2e.py) | タグの作成，割り当て，改名，移動と名前順への復帰を試します。再起動後に折りたたんだ状態でも順番を確認します。 |
| [原稿と書き出し](../tests/test_writing_e2e.py) | 未保存の原稿を開いたまま一覧で並べ替え，再引用と引用位置ごとのページを確かめます。コピーしたキーと CSL JSON の一致，上書きの拒否を確認します。 |
| [バックアップと復元](../tests/test_recovery_e2e.py) | 完全バックアップを作り，空でない復元先の拒否と別フォルダーへの復元を確認します。元の DB，設定，PDF を退避した上で，復元したビューと原稿を開き，添付と再生成した書誌をバイト単位で照合します。登録した元の出力先だけが書誌訂正に追随することも確かめます。 |
| [画面のフォント](../tests/test_font_e2e.py) | 書体を検索して見本を確認し，取消と保存を試します。見出しの描画を変更前後と再起動後で比較し，未導入の書体を指定したときの表示も確認します。 |
| [配色](../tests/test_theme_e2e.py) | ダークの選択を取り消した場合と保存した場合を比較し，再起動後の配色とライトへの復帰を確認します。 |

ウィンドウの操作には描画領域 1,600 × 890 px とデスクトップ用シェルのフォントを使います。画面構成を変更したときは，失敗した操作に対応する位置と待機条件を確認してください。Windows の日本語入力，表示倍率や GPU の違いは対象の実機で確認します。

### LibreOffice Writer で引用から再起動までを確認する

[Writer の操作ガイド](writer-ja.md)も参照してください。拡張機能のビルドには標準開発シェル，アプリ本体のビルドと画面試験にはデスクトップ用シェルを使います。

```sh
mise run library:build
mise run writer:package
```

出力は `tools/gpui-probe/target/debug/scrinium-bib` と `target/ScriniumWriter.oxt` です。配布用のアプリには試験用の `--writer-sample` を含めません。

| タスク | 検査する範囲 |
| --- | --- |
| `mise run test:writer` | Writer を起動せず，重複の検出，接続が切れた場合の中止，保存した ODT の読み取りを検査します。`mise run QA-full` に含まれます |
| `mise run writer:package` | オフラインの検査を実施し，Python UNO の拡張機能を作ります |
| `mise run writer:live` | 専用の仮想画面で拡張機能の導入，編集，照合，保存・再起動，投稿用の複製，解除を試します |
| `mise run writer:e2e` | Java UNO による独立した試験です。実際に Writer を起動し，見本文献の引用，文献一覧の作成と 2 回の更新，ODT の保存と再起動を検査します |

製品の操作を確認する `writer:live` には LibreOffice Writer と PyUNO，Python 3.11 以降，Xvfb，xauth，xdotool が必要です。Debian 13 では `libreoffice-writer python3-uno xvfb xauth xdotool` を導入し，`/usr/bin/python3 -c "import uno"` を確認します。異なる配置では，これらの実行ファイルを含むディレクトリを `SCRINIUM_WRITER_TOOLS` で指定できます。Writer では通常のユーザープロファイルを開きません。テスト用の一時ライブラリと専用プロファイルを使用します。

[文書操作](../tests/writer_live/run.py)，[アプリと Writer の連携](../tests/writer_live/lifecycle.py)，[メニューからの操作](../tests/test_writer_extension.py)を順に実行します。Writer 拡張機能の実行に Java は不要です。

予備検証を再現する `writer:e2e` には LibreOffice Writer，Java UNO バインディング，Java のソースファイルを実行できる JDK 21 が必要です。Ubuntu 24.04 では `libreoffice-writer`，`liblibreoffice-java`，`openjdk-21-jdk-headless`，`fonts-noto-cjk` を導入してください。既定では PATH 上の `soffice` と `java`，`/usr/share/java/libreoffice.jar` を使用します。別の配置では，それぞれ `SCRINIUM_SOFFICE`，`SCRINIUM_JAVA`，`SCRINIUM_UNO_JAR` に絶対パスを指定できます。

Java 版の試験は一時ディレクトリに専用のプロファイルと新しい文書を作ります。UNO は試験中だけループバック接続を受け付けます。通常の原稿やライブラリは使いません。書込みの応答が途切れた場合は再送せずに中止します。環境が不足しているときも試験は失敗します。最後に `PASS B3.reopen` と `PASS Writer shutdown and cleanup` を確認してください。

[自動試験の実装](../tests/writer/run.py) · [GitHub Actions](../.github/workflows/writer.yml) · [検証記録](internal/writer-24-research-ja.md) · [対応範囲](internal/v0.8.x-plan-ja.md)

### Quarto で文献の対応を確認する

[Quarto CLI](https://quarto.org/docs/get-started/) を用意し，`mise run test:quarto` を実行します。PATH にない場合は `QUARTO_BIN` に実行ファイルの絶対パスを指定してください。通常のビルドや書誌ファイルの保存に Quarto は不要です。

[検証用の原稿](../tests/fixtures/smoke.qmd)と Rust が生成した CSL JSON，BibLaTeX，BibTeX を使います。書誌の訂正前後で HTML と DOCX を生成し，本文 3 か所の延べ 4 引用と，文献表 3 件の対応を調べます。試験に使うのは架空の文献です。

[Quarto 2](https://github.com/quarto-dev/q2/releases) で日本語キーの別名を検証するには，`q2` と DOCX 用の Pandoc を用意します。`cargo build --locked -p reference-citation --example quarto_fixture` の後に `python3 tests/test_quarto.py target/debug/examples/quarto_fixture --q2` を実行します。必要なら環境変数 `Q2_BIN` に実行ファイルの絶対パスを指定します。日本語キーを含む見本文献を 3 形式で出力し，訂正前後の HTML と DOCX で，本文の 4 箇所のリンクと文献表の 3 件を照合します。確認した組み合わせは q2 2.0.55 と Pandoc 3.15 です。

Pandoc の citeproc を直接試す場合は，`cargo build --locked -p reference-citation --example quarto_fixture` の後に `python3 tests/test_quarto.py target/debug/examples/quarto_fixture --pandoc` を実行します。

### 識別子の問い合わせを確認する

通常のテストは固定した応答で，識別子の不一致，応答サイズ，重複の検出，確認前の DB への書込がないことを検査します。公開された識別子で Crossref と PubMed への実際の通信を試すには，デスクトップ用シェルで次を実行します。

```nu
with-env {SCRINIUM_TEST_LOOKUP: "1"} {
    cargo nextest run --locked --manifest-path tools/gpui-probe/Cargo.toml --features library --bin scrinium-bib opt_in_live_lookup
}
```

## Linux と Windows の x64 版をビルドする

Linux または WSL2 の標準シェルで次のタスクを実行すると，Nix の `cross` シェルに切り替えてリリースビルドを行います。初回はツールチェーンの取得にネットワーク接続が必要です。繰り返しビルドするときは，先に `./scripts/dev.nu cross` でシェルを開いておくと，毎回の切り替えを省けます。

| コマンド | 実行ファイル |
| --- | --- |
| `mise run build:linux` | `target/x86_64-unknown-linux-musl/release/reference-cli` |
| `mise run build:windows` | `target/x86_64-pc-windows-gnu/release/reference-cli.exe` |
| `mise run library:build:linux` | `tools/gpui-probe/target/x86_64-unknown-linux-gnu/release/scrinium-bib` |
| `mise run library:build:windows` | `tools/gpui-probe/target/x86_64-pc-windows-gnu/release/scrinium-bib.exe` |

**配布には [cargo-dist による検証済みアーカイブ](distribution-ja.md#開発環境で検証する) を使ってください。** 配布対象は GUI の実行ファイル 1 個です。PDF を開くと同じ実行ファイルを別プロセスで起動します。フォントが埋め込まれていない日本語の PDF には，OS にインストールされた日本語フォントを使います。`reference-cli` は開発用に残してあり，`mise run perf:library` で性能を計測できます。

Linux 版のリンカーは [mold](https://github.com/rui314/mold#verify-that-you-are-using-mold) です。CLI は musl と SQLite を含めて完全静的リンクにし，`readelf` で動的ローダーと共有ライブラリへの依存がないことを確認します。

上表の開発向け Linux GUI は GPUI が実行時に描画ライブラリを読み込むため，glibc などを動的にリンクします。実行には Nix ストア内の動的ローダーと共有ライブラリが必要です。ビルドした環境で `./scripts/dev.nu desktop` を開き，表の実行ファイルを起動してください。

[配布用の `mise run dist:linux`](distribution-ja.md) はシステムのローダーを使い，Nix ストアへの実行時依存がないことを検査します。Windows 向けの ZIP は `mise run dist:windows` で作成できます。

Windows 版は [mold が Windows の実行形式に対応していない](https://github.com/rui314/mold/discussions/1469)ため，MinGW-w64 を使います。SQLite と MinGW のランタイムは静的にリンクします。`msvcrt.dll` など Windows 標準の DLL は必要です。ビルド後に `objdump` で直接参照する DLL を調べ，[許可したシステム DLL](../scripts/build.nu) 以外を検出するとタスクは失敗します。GUI 用の Direct3D 11 シェーダーは，GPUI に付属するソースから `vkd3d-compiler` で生成します。

## WSLg・Linux で描画を試す

WSL2 では Windows 側の GPU ドライバーと WSLg を用意します。[Microsoft の WSLg 手順](https://learn.microsoft.com/ja-jp/windows/wsl/tutorials/gui-apps) と [GPUI の Linux 向け手順](https://gpui.rs/docs/platforms/linux/) を参照してください。direnv でデスクトップ用の環境を有効にしている場合は，次の 1 行目を省略できます。

```sh
./scripts/dev.nu desktop
mise run setup:desktop
mise run gpu:gpui
```

[診断プログラム](../tools/gpui-probe) は独立した Cargo ワークスペースです。初回は依存の取得にネットワークが必要です。メモリが足りない場合は `CARGO_BUILD_JOBS=4 mise run gpu:gpui` で並列数を抑えてください。起動後は日本語を含む小さなウィンドウを約 1 秒表示し，端末に GPUI が選んだデバイスを出力します。`software = true` は CPU 描画です。デバイス情報を取得できない場合は GPU 利用を未確認とします。

| 切り分けたいこと | コマンド |
| --- | --- |
| Vulkan に見える GPU と CPU | `mise run gpu:info` |
| Wayland の EGL と Vulkan 10 フレーム | `mise run gpu:wayland` |
| X11 の GLX と Vulkan 10 フレーム | `mise run gpu:x11` |
| GPUI を Wayland または X11 に限定 | `env -u DISPLAY mise run gpu:gpui` または `env -u WAYLAND_DISPLAY mise run gpu:gpui` |
| 診断プログラムの Clippy，RustSec，依存元 | `mise run gpu:check` |

デスクトップ用シェルは BIZ UD ゴシックを Fontconfig に追加します。WSL の Direct3D 12 ライブラリがあるときは Nix の Mesa を接続します。Vulkan のドライバーを指定しない場合の候補は Dozen と CPU 描画用の Lavapipe です。Dozen は試験用で，Vulkan 準拠の保証はありません。実際に選ばれたデバイスは各プログラムの出力で確認してください。

## Windows 11 x64 で確認する

[GPUI の Windows 向け手順](https://gpui.rs/docs/platforms/windows/) に沿って MSVC の C++ デスクトップ開発ツール，Windows SDK，rustup を用意します。Developer PowerShell で `rustc -vV` の host が `x86_64-pc-windows-msvc` であることを確認します。

`cargo-nextest` が未導入の場合は `cargo install --locked cargo-nextest` でインストールします。次の 1 行目でバージョンを確認してから，本体の検査と描画診断を実行します。

```powershell
cargo nextest --version
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo nextest run --locked --workspace
cargo test --locked --workspace --doc
cargo run --locked --manifest-path tools/gpui-probe/Cargo.toml
```

Windows ネイティブでの GPU・IME・Word COM の確認は別途行います。WSL2 での描画結果と未検証項目は[開発環境の検証記録](internal/environment.md)にまとめています。

## アドインなしの DOCX 執筆を検査する

[執筆手順](writing-ja.md#保存した-docx-を整形する) · [開発計画](internal/v0.9.x-plan-ja.md) · [WordCraft の評価](internal/docx-25-results-ja.md)

`cargo nextest run --locked -p reference-word-docx` で仮引用の解析と書き出しを検査します。`mise run library:e2e` は仮想画面で Word プロジェクトの登録，再起動，引用のコピー，未解決キーの修正とプレビューの更新を試します。[独立した XML 検査](../tests/test_word_drafts.py) は，デバッグ版が出力した 3 形式の表示，引用順，識別情報とフィールドのロックを確認します。どちらも Office は不要です。

LibreOffice がある場合は次の追加試験で，Writer が作成した DOCX を処理し，各形式を再度 Writer で開きます。試験専用の一時プロファイルを使用します。必要に応じて `--soffice` で実行ファイルを指定してください。

```sh
mise run library:build
python3 tests/test_word_drafts.py tools/gpui-probe/target/debug/scrinium-bib
```

## Word 連携の試作を検査する

対象は Windows 11 x64 とデスクトップ版 Word x64 です。**試験版は文書の内容を変更できます。** 実機の受入試験は進行中です。通常のアプリや配布用 ZIP には試作用 DLL を含めていません。[検証記録と制約](internal/word-20-results-ja.md)も確認してください。

[文書の判定と操作計画](../crates/reference-word/src/lib.rs)は本体のワークスペースにあり，Word なしでテストできます。独立した [COM アダプター](../crates/reference-word-ffi/Cargo.toml) は既定で `unsafe` を拒否し，`src/abi/` だけに例外を設けます。[規約](../AGENTS.md)に従い，例外の範囲と Windows 向けの Clippy を確認してください。

[Word 実機の自動試験](word-e2e-ja.md)では，白紙から引用を 3 箇所に挿入し，文献一覧を更新して，保存後に Word を再起動します。Windows では `mise run word:qa -- --word-e2e`，WSL の全体検査では `mise run QA-full -- --word-e2e` を使います。フラグを省略すると Office は起動しません。

### ビルドと自動試験

Linux・WSL2 のリポジトリ直下で実行します。最後のタスクでは Nix のクロスコンパイル用シェルを使います。

```sh
mise run lint:rust-policy
cargo nextest run --locked -p reference-word -p reference-word-docx
mise run test:word-ffi
./scripts/dev.nu cross -c mise run word:windows
```

出力先は `crates/reference-word-ffi/target/x86_64-pc-windows-gnu/release/` です。[Word COM ワークフロー](../.github/workflows/word.yml)は同じビルドのテスト実行ファイルと DLL を Windows 上で読み込み，Office を起動せずに検査します。登録試験は専用の一時キーに限定し，変更をロールバックします。

Windows の Developer PowerShell から MSVC で直接試す場合は，リポジトリ直下で次のコマンドを実行します。

```powershell
$manifest = "crates/reference-word-ffi/Cargo.toml"
cargo clippy --locked --manifest-path $manifest --all-targets -- -D warnings
cargo nextest run --locked --manifest-path $manifest
cargo build --locked --manifest-path $manifest --release
python tests/test_word_com.py crates/reference-word-ffi/target/release/scrinium_word.dll
```

### 本体と組み合わせて試す

Word を導入していない環境では，リボンの XML，COM の呼び出し，パイプ通信，模擬文書の書き込みと GPUI の操作を別々に検査します。Windows 用の試験版は次のコマンドで作ります。

```sh
mise run library:check
mise run library:e2e
mise run perf:library
./scripts/dev.nu cross -c mise run word:desktop
```

出力は `tools/gpui-probe/target/x86_64-pc-windows-gnu/word-preview/scrinium-bib.exe` です。通常の `release/` や配布 ZIP と分けています。実行ファイルに DLL とその依存ライブラリのライセンスを埋め込みます。ビルド中に Word への登録は行いません。

以下は後日 Windows で行う受入試験の手順です。**試験専用のライブラリと複製した文書を使ってください。** 本体は文書を保存しませんが，Word の自動保存が有効なファイルでは編集が保存される可能性があります。

1. Word を終了します。以下の手動登録を試した環境では，先に同じ手段で解除します。試験版 EXE は自分だけが書き込めるローカルフォルダーに置き，試験用ライブラリを開きます。
2. 「設定」→「PDF と引用」→「Microsoft Word 連携」でパスを確認し，「登録・更新」を選びます。この操作は設定画面の保存と独立しています。ライブラリに不透明な識別子を追加し，現在の Windows ユーザーにだけ登録します。ライブラリの切替や EXE の移動後は，必要な場所で登録を更新します。
3. Word の「ファイル」→「オプション」→「アドイン」で「COM アドイン」を選び，「設定」から「Scrinium Word Probe」を有効にします。初期状態では自動読込を要求しません。「連携状態を確認」はファイルと登録の照合です。リボンから「接続確認」も試します。
4. 本文中の挿入点で「引用を挿入」を選び，検索画面の文書名と位置を確認します。題名，著者，誌名，年，DOI，PMID，引用キーで検索できます。上位 40 件から上下キーで選び，Enter で決定，Esc で取り消します。複数文献を引用する場合は Ctrl+Enter で順に追加し，Ctrl+Shift+↑↓ で並べ替えます。検索中は本文や挿入点を変えないでください。
5. 引用の内側にカーソルを置き，「引用を編集」で文献の順序，ページ，接頭辞・接尾辞，著者・年・題名の表示を調整します。「引用の PDF を開く」で，照合できた文献の主添付を確認できます。
6. 「文献一覧を挿入」で場所を指定します。引用の移動や削除後は「文献一覧を更新・再確認」を使います。既存の書誌を直すときは，本体で訂正後に「書誌の訂正を確認」で同じ文献を選び，変更前後を確認して承認します。
7. 処理途中で止まった場合は，元のウィンドウを開いたまま本文と資料を点検します。「文献一覧を更新・再確認」で件数を照合し，再開を承認します。この操作は未完了の処理を再実行しません。対応が壊れた場合は試験前の複製に戻ります。元のウィンドウを閉じた場合は文書を手動で確認してから Word を再起動します。
8. 検査後はアドインのチェックを外し，Word を終了してから試験版の設定で「登録を解除」を選びます。使用中だった旧 DLL は，Word 終了後の「連携状態を確認」や次回の更新・解除で回収します。変更されたファイルや未登録の版は削除しません。

### 保存した Word 原稿を比較する

v0.6.5 以降は通常配布版でも「引用・文献表」→「Word 原稿の整形」で，保存済みの DOCX を開きます。Word の起動やアドイン登録がなくても，この画面は使用できます。元のライブラリがない環境では，文書内の資料で整形し，書誌を BibTeX に救出できます。

「自動」は保存後の変更を約 2 秒ごとに確認します。「一時停止」は比較表示を固定し，「手動」は「再読込」で更新します。どの場合も，書き出すときは新しいファイル名を指定します。整形した見本を投稿用に固定する場合は，まず「CSL 整形版」を保存し，そのファイルを開いて「投稿用 DOCX」を選びます。

引用を編集できる状態で共有するには，Scrinium で Word 標準の引用を挿入した原稿を CSL 整形前の状態で開き，「Word 標準 DOCX」を選びます。保存名の候補は `原稿名-word-standard.docx` です。元の引用フィールド，文献一覧，文書内の資料をそのまま残します。ロック済みの整形版や他社製の引用が混在した原稿は対象外です。

出力と自動試験には Word も EndNote も不要です。COM アドインの正式対応には実機での AT-05・06 が必要です。[AT-07 の EndNote 変換手順](internal/word-21-results-ja.md)は任意の互換性検証用で，リリース条件には含めません。

`mise run library:e2e` は独立した仮想画面で原稿の比較と文献の選択を試し，合成 DOCX からの複製と書誌の出力を検査します。GUI の操作を省いて複製処理だけを確認するには，次のコマンドを使います。

```sh
mise run library:build
python3 tests/test_word_documents.py tools/gpui-probe/target/debug/scrinium-bib
```

### 独自形式の保持を別の文書で調べる

次のコマンドは架空の資料と引用だけを含む DOCX を新規作成します。既存ファイルには上書きしません。Word 標準の引用を試す文書とは分けます。

```sh
python3 -B tests/test_word_ooxml.py --write-fixture trial.docx
python3 -B tests/test_word_ooxml.py --check trial.docx
```

実機試験では別名で保存した複製を `--check` に渡します。引用をコピーして貼り付けた状態では識別子の重複を検出し，元に戻して保存した複製では対応が復元されるかを確認します。検査対象はこの試験用データに限ります。

### 登録なしで文書を調べる

Windows のローカルディスク上で，ビルドした `word-probe.exe` のディレクトリに移動します。Word が起動していない状態，起動後に文書がない状態，空の試験文書を開いた状態で順に確認します。

```powershell
.\word-probe.exe --inspect
$LASTEXITCODE
```

終了コードは 0 が読取成功，1 が状態の変化や取得エラー，2 が引数エラー，3 が起動中の Word を取得できない状態，4 が文書なし，5 が応答拒否です。複数の Word プロセスがある場合に対象を選ぶ機能はありません。

本文の文字列やファイルパスは取得しません。文書名も必要なときだけ `--inspect --show-name` を使ってください。名前はエスケープして表示します。範囲選択，図形，保護，変更履歴などは `blocker` に列挙します。本文以外の領域まで照合していないため，読取成功時も常に `write_allowed=false` です。

### DLL 単体でリボンの接続を確認する

この手順は本体の設定による登録と併用できません。単体登録には検索先がないため，「接続確認」だけを試します。

Word のビット数は「ファイル」→「アカウント」→「Word のバージョン情報」で確認します。作業中の文書を保存して Word を終了します。自分でビルドした `scrinium_word.dll` と `word-registration.exe` を，同じ利用者だけが書き込めるローカルフォルダーに置きます。そのフォルダーで通常権限の PowerShell を開きます。

```powershell
.\word-registration.exe register
```

現在の利用者の COM クラスと Word 用の登録に限定します。初期値は `LoadBehavior=0` です。既存の登録と競合する場合は上書きしません。`regsvr32` は使いません。

Word の「ファイル」→「オプション」→「アドイン」で管理対象を「COM アドイン」にし，「設定」から「Scrinium Word Probe」を有効にします。試験文書を開き，「Scrinium」タブの「接続確認」を押します。ダイアログの表示，文書が変更されないこと，Word を通常終了できることを記録します。管理ポリシーや署名要件で読み込めない場合は，制限を解除せずに記録してください。

試験後はチェックを外して Word を終了し，**ファイルを移動・削除する前に** 同じ場所で次を実行します。

```powershell
.\word-registration.exe unregister
```

DLL の位置や登録値が一致しない場合，未知の値やサブキーがある場合は，解除を中断します。別の登録を一括削除しないでください。使用中の DLL は Word が終了するまで保持されるため，差し替え時にも Word の終了が必要です。

## OSS ライセンスの更新

GUI のビルド時に [notices.py](../tools/gpui-probe/notices.py) が，対象 OS の Cargo 依存関係をオフラインで読み，本文を圧縮して実行ファイルに組み込む。画面を閉じると展開した一覧は解放される。GUI を起動せずに `scrinium-bib --licenses-json` の標準出力からも取得できる。

- 本体の `LICENSE` と CSL の `NOTICE.txt` を収録する。Hayro を更新するときは，各クレートのライセンスに加えて，Foxit 標準フォント，Adobe CMap，ICC プロファイルの出典と権利表示を確認する。Kurbo 由来のコードや PDF.js，Apache PDFBox，OpenJPEG からの移植部分の表示も見直し，[権利表示のテスト](../tests/test_notices.py)と[配布物の検査](../tests/test_distribution.py)を更新する。
- Rust の通常依存をたどり，ビルド専用と手続きマクロを除く。各クレートのルートにあるライセンス，権利表示，manifest で指定したファイルを収録する。本文が見つからない場合は [supplemental.json](../tools/gpui-probe/supplemental.json) の同名・同版の記録を使う。登録がなければビルドが失敗するので，公開元の該当版の原文と URL を確認して追加する。
- MPL 2.0 の第 3.2 条に対応するため，`option-ext` はライセンスに加えて同じ版のソース，元の Cargo マニフェスト，配布元の URL を収録する。更新時はソースの構成を再確認する。
- `mac 0.1.1` と `seahash 4.1.0` には個別の本文が含まれない。Cargo の著者情報と SPDX の標準文であることを明記した。依存の更新時は個別の著作権表示，内部に同梱された別のソフトウェア，フォント等の追加条件も確認する。
