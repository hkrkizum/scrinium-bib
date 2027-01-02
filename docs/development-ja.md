# Scrinium Bib 開発者マニュアル

検査の選び方と失敗時の調べ方は[品質検査の手引き](qa-ja.md)を参照してください。

[マニュアル一覧](README.md) · [配布物の検証とリリース](distribution-ja.md#開発環境で検証する) · [設計と試験の記録](internal/README.md)

[開発環境](#linuxwsl2-で開発を始める) · [プルリクエスト](#変更を提出する) · [画面試験](#実際のウィンドウで一連の操作を検査する) · [原稿の検証](#原稿ファイルを検証する) · [ビルド](#linux-と-windows-の-x64-版をビルドする)

Scrinium Bib は Quarto の書誌ファイルを更新し，Word や Writer で保存した原稿を読み取ります。原稿の整形とプレビューに Word，LibreOffice，専用のアドインは不要です。Rust のコードは [crates/](../crates/) に集めています。[本体・CLI・QA の 15 パッケージ](#本体の構成とテスト)はルートの Cargo ワークスペースを共有し，比較実験用の 3 パッケージはそれぞれ独立しています。

| 目的 | Nix のシェル | 主なコマンド |
| --- | --- | --- |
| コミット前の検査，文書の変更 | `default` または `desktop` | `mise run qa:fast` |
| 本体のテスト，画面試験，短時間の性能試験と監査 | `desktop` | `mise run qa:full` |
| 画面を使わずに文献や研究の操作を試す | `default` または `desktop` | `cargo nextest run --locked -p reference-services --test public` |
| ローカルのサービスと推論の検査 | `default` または `desktop` | `mise run runtime:check` |
| GUI，端末のサービス，推論，PDF をまとめて検査 | `desktop` | `mise run product:check` |
| 全ワークスペースの Clippy 検査 | `desktop` | `mise run lint:rust` |
| DOCX・PDF・推論の比較ツールを検査する | `desktop` | `mise run compare:check` |
| アプリを起動する | `desktop` | `mise run library` |
| GUI と PDF の検査，仮想画面での操作試験 | `desktop` | `mise run library:check`，`mise run library:e2e` |
| 配布用のアーカイブをビルドして検査する | `cross` に自動で切り替え | `mise run dist:linux`，`mise run dist:windows` |

## Linux・WSL2 で開発を始める

x86_64 Linux で Nix の `nix-command` と `flakes` を有効にします。起動スクリプトを実行するには，開発シェルに入る前から Nushell（`nu`）が使える必要があります。

### 手動でシェルを開く

リポジトリを取得し，[`mise.toml`](../mise.toml) と [起動スクリプト](../scripts/dev.nu) の内容を確認してから，次のように初期設定を行います。自分のフォークを使う場合は URL を置き換えてください。

```sh
git clone https://github.com/hkrkizum/scrinium-bib.git
cd scrinium-bib
./scripts/dev.nu desktop
```

シェルが開いたら，リポジトリのルートで次を実行します。

```sh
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

direnv でプロジェクトに入ったときや `./scripts/dev.nu` で対話シェルを開いたときに，[起動バナー](../scripts/dev/welcome.nu) が表示されます。もう一度見るには `mise run welcome` を実行してください。

Rust，Python，Nushell，SQLite のバージョンは起動した環境から取得します。GPUI と wgpu は[ルートの Cargo.lock](../Cargo.lock) に記録されたバージョンです。デスクトップ用シェルでは Vulkan ローダーと Wayland クライアントのバージョンも表示します。

### SHA-256 形式の Git リポジトリでの起動

引数なしの `nix develop` は [ローカルの Git リポジトリを自動検出します](https://nix.dev/manual/nix/2.33/command-ref/new-cli/nix3-flake.html#path-like-syntax)。このリポジトリを Determinate Nix 3.17.0（Nix 2.33.3）で試したときは，`flake.nix` の評価前に `unknown object format 'sha256'` で停止しました。Git で追跡済みのファイルでも発生します。

[`./scripts/dev.nu`](../scripts/dev.nu) は flake の評価に必要な設定とスクリプトだけを一時ディレクトリにコピーし，`path:` を指定して Nix を起動します。作業場所はリポジトリのルートのままです。Git の設定変更や履歴変換は不要です。

direnv も同じスクリプトで作った flake を使います。nix-direnv があれば，設定が変わるまでキャッシュを再利用できます。`nix develop path:.` は `.git`，ビルド成果物，未追跡ファイルも Nix ストアに取り込み得るため，実データはリポジトリの外に置いてください。

## 変更を提出する

[開発規約](../AGENTS.md) に沿って作業ブランチを作成し，先に失敗するテストか再現手順を用意します。テストデータには架空の文献を使ってください。

**`mise run qa:full` で共通の検査をまとめて実行できます。** 単体・結合試験，依存方向の検査，比較ツール，画面操作，Pandoc の出力，依存監査，短時間の性能試験を含みます。デスクトップ用シェルで実行してください。[Build ワークフロー](../.github/workflows/build.yml)の Full では，さらに外部資産を使う `qa:external` と各 OS の配布物の検証を行います。

```sh
mise run qa:full
```

文書だけを変更したときは `mise run qa:fast` で表記や書式を確認できます。Quarto CLI による[実際の出力試験](#quarto-で文献の対応を確認する)や，LibreOffice による[原稿の再読込](#原稿ファイルを検証する)は個別に実行します。

### GitHub Actions の検査範囲

作業ブランチの自動検査は PR の作成時と更新時に走ります。同じ PR に続けて push すると古い実行を中止します。`main` の更新時はマージした変更を改めて検査します。PR の作成前に試すには [Build](https://github.com/hkrkizum/scrinium-bib/actions/workflows/build.yml) の「Run workflow」でブランチを選択してください。

最初の changes ジョブが[版番号の一致](distribution-ja.md#検証済みのコミットにタグを付ける)を確認し，[変更ファイルを分類](../scripts/ci/scope.nu)します。PR ではマージ先のコミットと検査対象のマージ結果を比較します。`main` では push 前後のコミットを比較します。最後のコミットが文書だけでも，先に変更したコードが検査対象に残ります。

| 検査範囲 | 適用条件 | 実行する検査 |
| --- | --- | --- |
| Fast | 比較元と対象の両方で[配置規約](../qa/policy.toml)が有効で，許可された文書と画像だけを変更 | `mise run qa:fast`。コアの Clippy，Mille，文書と配置，自動化の回帰試験を含みます |
| Full | コード，設定，見本，実験を含む変更，権限変更，不明な差分，手動ビルド，マージキュー | `mise run qa:full` で Fast と追加検査を実行し，`mise run qa:external` と [Linux・Windows の配布と起動の検査](distribution-ja.md#リリースを公開する)を行います |

比較できない場合，差分が空の場合，Fast が無効の場合は Full に進みます。文書領域に規約外のファイルがあれば，どちらでも配置検査が失敗します。文書だけの変更にも Nix を使います。実行結果の Summary で比較した SHA，変更数，判定理由を確認してください。

両方で [QA complete](../scripts/ci/evidence.nu) が必須の検査 ID と実行結果を照合します。ブランチ保護を切り替える場合，まず PR の Checks に表示される名前と現在の必須チェックを照合してください。管理者が `QA complete` を必須に設定し，配布ジョブなど Full 専用のチェックを必須から外します。ワークフローを変更しただけでは，GitHub 側の保護設定は変わりません。

`v` で始まるタグの push では，`main` への push で同じコミットの Full に合格した[配布物を再利用](distribution-ja.md#検証済みのコミットにタグを付ける)できます。Fast だけに合格した場合や配布物が失効した場合は，同じコミットで Full を実行します。

**公開せずに配布手順を試すには**，手動実行の `release_test` を選びます。どちらも `release-test` ジョブで配布物と SHA-256 のファイルを照合し，`publish` ジョブは実行しません。

- `reuse` は選択したコミットで[再利用できる成果物を検索](../scripts/ci/release.nu)します。`main` への push で Full に合格した SHA を選んでください。見つからなければ試験は失敗します。
- `fallback` は成果物がない状態を再現し，選択したコミットで Full とビルドを行います。保存済みの成果物は削除しません。

### キャッシュの再利用

[環境の準備](../.github/actions/setup/action.yml)では，Nix より先に[固定版の Nushell](../.github/actions/nu/action.yml) を取得し，SHA-256 を照合してから展開します。Nix の開発環境はデスクトップ用と配布用の 2 種類です。配布用は Linux 版と Windows 版で共有し，Linux のジョブが保存します。

Rust の依存関係のキャッシュはデスクトップ，Linux 配布，Windows 配布の 3 種類です。いずれのジョブもルートの `target/` にある依存ライブラリを再利用します。デスクトップ用のキャッシュには，比較実験用の 3 ワークスペースも含めます。

[Build](../.github/workflows/build.yml) の共通検査と [Performance](../.github/workflows/performance.yml) は `desktop` の依存を共有します。[共通設定](../scripts/ci/cache.nu)がキャッシュを検索する前に `CARGO_BUILD_JOBS=2`，`CARGO_INCREMENTAL=0`，`CARGO_TERM_COLOR=always` を設定します。配布用の `cross` は 4 並列のままです。Cargo の色設定だけでも復元キーが変わります。片方のワークフローだけにビルド用の環境変数を追加するときは，キーに含まれるかを確認してください。

Build が保存するのは `main` の更新時とブランチの手動実行時です。PR とリリースタグでは読み出しだけを行います。GitHub は[参照できるキャッシュをブランチごとに制限](https://docs.github.com/actions/reference/workflows-and-actions/dependency-caching#restrictions-for-accessing-a-cache)します。作業ブランチで保存したキャッシュを `main` から参照することはできません。キャッシュがない場合も通常どおりビルドします。

### コミット前の検査

`mise run setup:hooks` は，このリポジトリの Git フック用ディレクトリに [`prepare-commit-msg`](../scripts/git-hooks/prepare-commit-msg) をコピーします。クローンしたときとフックを更新したときに実行してください。`core.hooksPath` が設定済みの場合や，同名の独自フックがある場合は上書きせず停止します。

- フックは `main` への直接コミットを拒否します。ローカルでマージコミットを作成する場合は例外です。
- 通常のコミットとマージコミットの作成前に，未ステージの変更を含む作業ツリーで `mise run qa:fast` を実行します。検査に失敗したら修正してから再度コミットしてください。
- `prepare-commit-msg` は `--no-verify` 指定時にも動作します。リモートの `main` への直接 push は GitHub のブランチ保護で禁止しています。

### プルリクエストを作成する

変更を作業ブランチにコミットし，`main` への反映はプルリクエスト（PR）を通してください。以下のタスクでは `origin` の同一リポジトリ内で作成元とマージ先を選びます。開発シェルには GitHub CLI が含まれます。初回は `gh auth status` で認証状態を確認し，必要に応じて `gh auth login` を実行します。

```nu
mise run PR
```

1. 作成元を検索して選びます。ローカルとリモートで内容が異なる場合は `topic` と `origin/topic` を区別します。`main` は作成元に選べません。
2. マージ先を選びます。先頭は `origin` の `main` です。新規コミットがない場合や，同じ組み合わせの PR が開いている場合はここで終了します。
3. [作成タスク](../scripts/dev/create_pr.nu)が選択したコミットを一時作業ツリーに展開し，マージ先との共通祖先からの全差分が文書だけなら `mise run qa:fast`，それ以外や比較できない場合は `mise run qa:full` を実行します。未コミットの変更は検査や提出の対象外です。リモート版を選んだ場合は，そのコードをローカルで実行してよいか確認します。信頼できるブランチを選んでください。
4. コミット履歴から生成した下書きを確認します。Enter または `y` で Git のエディターを開き，1 行目にタイトル，次の行から本文を記入してください。`n` で編集を省略できます。
5. 最後の確認で `y` を入力すると，必要な場合だけ作成元のコミットを push し，PR の URL を表示します。Enter で取り消せます。検査中にリモートのブランチが更新された場合は，差分を確認してから再実行してください。

`mise run test:PR` で一時リポジトリを使った動作確認ができます。GitHub に PR は送信しません。

## 本体の構成とテスト

[ルートの Cargo.toml](../Cargo.toml) では，`members` に 15 パッケージを登録し，そのうち画面を使わない 11 パッケージを `default-members` に指定しています。リポジトリのルートで実行する場合，次のように対象を選べます。

| 検査する範囲 | コマンド | シェル |
| --- | --- | --- |
| 既定の 11 パッケージ | `cargo nextest run --locked` | `default` または `desktop` |
| 既定のうち共通ライブラリと CLI の 9 パッケージ | `mise run qa:test:core` | `default` または `desktop` |
| 既定のうち QA と E2E の 2 パッケージの単体・結合試験 | `mise run qa:automation:rust` | `default` または `desktop` |
| 残る 4 パッケージの Clippy とテスト | `mise run product:check` | `desktop` |
| ルートの全 15 パッケージの Rust テスト | `cargo nextest run --locked --workspace` | `desktop` |
| 実際の画面操作と Pandoc の出力 | `mise run qa:e2e` | `desktop` |

ルートの [Cargo.lock](../Cargo.lock) とビルド先の `target/` は 15 パッケージで共通です。使用するライブラリは選んだパッケージと機能で決まります。たとえば，`cargo tree --locked -p reference-services -e normal,build` で，共通サービスが GPUI に依存していないことを確認できます。

`qa:full` は既定の 11 パッケージに加え，`product:check` で次の 4 パッケージをまとめて検査します。作業中は個別に検査できます。

| パッケージ | 役割 | 個別の検査 |
| --- | --- | --- |
| [reference-runtime](../crates/reference-runtime/Cargo.toml) | 端末の設定，SQLite，HTTP，描画や推論を使うサービス | `mise run runtime:check` |
| [reference-inference](../crates/reference-inference/Cargo.toml) | 推論の応答検証と RTen・Candle の実装 | `mise run runtime:check` |
| [reference-pdf](../crates/reference-pdf/Cargo.toml) | Hayro による PDF の描画，文字抽出と検索 | `mise run pdf:check` |
| [scrinium-bib](../crates/scrinium-bib/Cargo.toml) | デスクトップアプリと描画診断 | `mise run library:check` |

比較実験用の [docx-compare](../crates/docx-compare/Cargo.toml)，[pdf-compare](../crates/pdf-compare/Cargo.toml)，[inference-compare](../crates/inference-compare/Cargo.toml) は，それぞれ独自の `Cargo.lock` を持ちます。ルートで `--workspace` を指定しても対象には含まれません。まとめて検査するには `mise run compare:check` を実行します。

`compare:check` は三つの比較ツールの全ターゲットに Clippy をかけます。三つのツールとも Rust のテストを nextest で実行します。PDF の見本生成，計測，画像と文字の比較は Rust で実装し，Nushell で試行を制御します。通常の検査に Word，PDFium，学習済みモデルや実論文は不要です。

実際の比較実験は [DOCX](internal/reviews/docx-25-results-ja.md)，[PDF](internal/research/pdf-17-ja.md)，[推論エンジン](../experiments/inference64/README.md)の手順を参照してください。推論の比較用クレートは既定で RTen を使います。実験用の GPU 構成はデスクトップ版には含めていません。

ルートの 15 パッケージは[配布版の番号を共有](distribution-ja.md#検証済みのコミットにタグを付ける)します。共通ライブラリの依存を変更したら，そのライブラリを使う比較ツールでも `Cargo.lock` を更新し，変更したロックファイルをまとめてコミットしてください。

本体では，外部依存のない `reference-domain` が文献や研究の規則を，`reference-application` が操作の手順と保存側に求める契約を定めます。`reference-services` は，この二つを使って文献の登録，研究の評価，添付，書誌の出力などを組み合わせます。

文献ファイルの解析には `reference-import`，保存には SQLite を同梱する `reference-storage`，引用と文献表の整形には `reference-citation` を使います。`reference-word` は引用フィールドと文書内の書誌を，`reference-word-docx` は保存済み DOCX と ODT を扱います。`reference-cli` は合成データで性能を測る開発用コマンドです。

Rust のバージョンとコンポーネントは Nix と Windows の rustup で [rust-toolchain.toml](../rust-toolchain.toml) を共有します。Nix の標準シェルとデスクトップ用シェルには `cargo-nextest` が入っています。

`mise run test` は既定のパッケージのほか，PR 作成タスクと実験用の試験も実行します。既定の Rust テストとドキュメントテストに絞るときは次のコマンドを使います。画面，GPU，Office は不要です。

```sh
cargo nextest run --locked
cargo test --locked --doc
```

すべてのワークスペースで，テストを含めて `unsafe` をビルド時に禁止します。Clippy では `unwrap()`，`expect()`，`panic!()`，`unreachable!()` も禁止します。いずれも `forbid` に設定しているため，`#[allow(...)]` で解除できません。本体にクレートを追加するときは，その `Cargo.toml` の `[lints]` に `workspace = true` を指定します。

### 画面を使わずにサービスを検査する

- **保存先や外部処理を自分で選ぶ場合**は，[公開 API の試験](../crates/reference-services/tests/public.rs)を参照してください。メモリ上の保存先で登録の成功，保存先の異常，編集時の競合を再現できます。研究の操作と応答も [reference-services の契約](../crates/reference-services/src/contracts/research.rs)を使います。
- **実際の SQLite や端末の設定を使う場合**は，[reference-runtime](../crates/reference-runtime/src/lib.rs) を利用します。[ローカルの試験](../crates/reference-runtime/tests/local_client.rs)は一時ディレクトリにライブラリを作成し，登録，書誌の出力，編集後の古い情報での出力拒否を確認します。
- **推論の通信だけを検査する場合**は，[Transport](../crates/reference-inference/src/session.rs) でワーカーの応答を再現できます。

次の試験はどれも GPUI をビルドせずに実行できます。上から順に，共通サービスの公開 API，ローカルのサービスを使う例，推論を検査します。

```sh
cargo nextest run --locked -p reference-services --test public
cargo nextest run --locked -p reference-runtime --test local_client
cargo nextest run --locked -p reference-inference
```

PDF や原稿の描画，ネイティブ推論を実際に動かすときは，対応するワーカーを起動できる実行ファイルが必要です。デスクトップ版以外のプログラムから指定する方法は[子プロセスの選択](internal/plans/injection-75-ja.md#子プロセスを選ぶ)を参照してください。

### デスクトップ版の依存方向

[設計と依存方向](architecture-ja.md)に，全クレートの役割，依存先，機能を追加する場所をまとめました。

[起動処理](../crates/scrinium-bib/src/main.rs)から各モジュールを組み合わせます。文献そのものの規則は共通の [reference-domain](../crates/reference-domain/src/lib.rs) に置きます。デスクトップ版で入力欄の値を文献に変換する処理や，選択と削除の規則は独立したライブラリ [scrinium_model](../crates/scrinium-bib/src/domain/mod.rs) に置きます。このライブラリが通常の依存先として使えるのは `reference-domain` だけです。

表のパスは `crates/` からの相対パスです。

| 変更したい内容 | 配置先 | 依存の扱い |
| --- | --- | --- |
| 入力の検証，引用の選択順，ページ位置，削除の確認 | `scrinium-bib/src/domain/` | 画面や DB のハンドルを受け取らず，値と判定結果を返す |
| 検索条件，コピー結果，研究の操作と応答 | `reference-services/src/contracts/` | `reference-runtime` はこの型を再公開する |
| 登録，編集，研究の採否，承認や書誌出力の手順 | `reference-services/src/` | 保存先や外部処理を呼び出し側から受け取る |
| キー割り当て，保存ビュー，設定値の規則 | `reference-runtime/src/policy/` | 設定ファイルの読み書きは同じクレートの `src/config/` に任せる |
| 接続の開始，書誌の保存，原稿の読取とページ描画 | `reference-runtime/src/services/` | 画面を参照せず，処理結果を呼び出し元に返す |
| 翻訳と表示部品 | `reference-runtime/src/locale/`，`scrinium-bib/src/widgets/` | 共通の文言や配色を個々の画面に置かない |
| 操作と画面の更新 | `scrinium-bib/src/ui/` | 画面からモデルやサービスを呼び出す。画面間の相互参照は作らない |

例として，選択した文献を並べる規則は [picks.rs](../crates/scrinium-bib/src/domain/picks.rs) にあります。一覧は選択操作を伝え，読み取り専用の ID 列を取り出します。Quarto の引用文字列は [reference-citation](../crates/reference-citation/src/quarto.rs) で組み立てます。

**依存方向だけを検査する**には `mise run architecture:check` を実行してください。`mise run qa:full` にも同じ検査が含まれます。標準シェルから実行すると，[検査スクリプト](../scripts/qa/architecture.nu) がモデルのコンパイル検査と cargo-bylaw の実行時にデスクトップ用シェルに切り替えます。コミット時の `mise run qa:fast` に含めるのは Mille と設定の検査までです。

1. [ルートの Mille 設定](../mille.toml)でクレート間の依存先を，[クレート別の設定](../crates/scrinium-bib/mille.toml)で内部の依存先を制限します。[構文検査](../crates/scrinium-bib/tests/architecture.rs)も同じ設定を使い，グループ化したインポート，`crate::` や `super::` から始まる参照，実行環境では無効な条件付きコードを確認します。`ui` 直下の機能同士については，明示したモジュール参照の循環も検出します。
2. `cargo check --locked -p scrinium-bib --no-default-features --lib` で，GUI を無効にした状態でモデルがコンパイルできることを確認します。
3. [検査スクリプト](../scripts/qa/architecture.nu)は [GUI](../bylaw-desktop.toml) と[ローカルのサービス](../bylaw-runtime.toml)の規則を組み込み，ルートの 15 パッケージを cargo-bylaw で一括解析します。比較ツールはワークスペースごとに解析します。モジュール間の循環と依存方向を検査し，同じ層の中の循環も検出します。
4. ローカルのサービスでは，設定，契約，サービス，文言，規則から GPUI への依存を禁止します。設定から保存クレートへの依存も検査します。GUI ではモデルから画面への逆依存や層をまたぐ循環を検査します。
5. 最後に[モデル単独の設定](../bylaw.toml)で，GUI を無効にした場合の依存先も検査します。解析が不完全な場合も失敗します。別のファイルで実装した同じ型のメソッド間の呼び出しまで，すべての循環を検出できるわけではありません。

[デスクトップ用シェル](../flake.nix)に [cargo-bylaw v0.1.1](https://github.com/danielgerlag/cargo-bylaw/tree/v0.1.1) が含まれます。[Nix のパッケージ定義](../nix/cargo-bylaw.nix)でソースと依存関係のハッシュを固定し，アプリと同じ Rust ツールチェーンでビルドします。初回は時間がかかります。次回からは Nix ストアの成果物を再利用します。GitHub Actions も既存のデスクトップ用 Nix キャッシュを使います。配布物には含めません。

対象を絞る場合は，デスクトップ用シェルでリポジトリのルートから次のいずれかを実行します。

| 対象 | コマンド |
| --- | --- |
| モデル単独 | `cargo bylaw check --config bylaw.toml` |
| ローカルのサービス | `cargo bylaw check --config bylaw-runtime.toml` |
| GUI を含むデスクトップ版 | `cargo bylaw check --config bylaw-desktop.toml` |

### クレートや依存を追加するとき

1. 新しいクレートは `crates/<名前>/` に置きます。本体に加える場合はルートの `members` に登録し，版番号を `version.workspace = true` で継承します。標準シェルでの検査に含める場合は `default-members` にも登録します。対象に応じて `qa:test:core`，`qa:automation:rust`，`product:check` の選択条件を確認してください。内部の非公開クレートへの依存には `path` を使います。
2. [Mille の設定](../mille.toml)で依存先のレイヤーと外部クレートを確認します。ルートでは全 Rust ファイルを，クレート直下の `mille.toml` では `src/` の各ファイルを 1 つのレイヤーに割り当てます。パスにはファイル名か，末尾が `/**` のディレクトリを指定します。テストやビルド専用の依存は本体と分けてください。
3. `mise run lint:architecture` で [対象範囲の検査](../tests/quality/test_architecture.nu)と Mille を実行します。空のレイヤー，割り当て漏れ，重複を検出します。Mille が `use` 文から取得できない依存にも対応するため，Windows 限定の依存を含めて Cargo の宣言と許可リストを照合します。
4. 独立したワークスペースを追加するときは，[mise のタスク](../mise.toml) に整形と Clippy の対象を登録します。[版番号の検査](../scripts/release/release_version.nu)，[CI の分類](../scripts/ci/scope.nu)，[キャッシュの対象](../.github/actions/setup/action.yml)も確認します。

### 主なタスク

| コマンド | 用途 |
| --- | --- |
| `mise run` | タスクを選択。非対話時は一覧を表示 |
| `mise run setup` | Rust，cargo-nextest，Python を確認し，メモリ上の SQLite FTS5 で日本語の trigram 検索を試す |
| `mise run lint:yomiyasu` | 日本語の表現と Markdown の書式を検査 |
| `mise run qa:fast` | 全ワークスペースの書式，Mille，本体の Clippy，スクリプト，配布計画を検査。自動修正は行わない |
| `mise run lint:coverage` | Rust ファイルのレイヤー割り当てと Cargo の依存宣言を検査 |
| `mise run lint:rust` | デスクトップ用シェルで本体と比較ツールの Clippy を実行。描画診断単独のビルド構成も検査 |
| `mise run version:check` | 本体，配布設定，各ワークスペースの版番号を読み取り専用で検査 |
| `mise run check` | 環境確認，整形検査，Clippy，Mille，設定の検査，本体のテストと依存ポリシーの確認 |
| `cargo nextest run --locked -p reference-storage --test registration` | 一時ファイルを使って文献の登録，保存，復元を検査 |
| `cargo nextest run --locked -p reference-storage --test search` | 検索，並べ替え，ページ分割，索引の再構築を検査 |
| `cargo nextest run --locked -p reference-storage --test advanced --test persistent_index` | 詳細検索，PDF の有無による絞り込み，索引の永続化と更新を検査 |
| `mise run perf:library` | [合成文献 10 万件で検索と一覧取得を計測](internal/reviews/library-results-ja.md)。一時ファイルを使い，各条件を 30 回ずつ実行 |
| `mise run perf:styles` | デスクトップ用シェルで[引用と文献表の整形時間](internal/research/style-performance-ja.md)を計測 |
| `mise run qa:test` | 単体・結合試験と依存方向の検査 |
| `mise run qa:e2e` | 仮想画面の 2 系統と Pandoc の出力を検査 |
| `mise run qa:audit` | 依存ポリシーと RustSec 勧告，公開撤回を検査 |
| `mise run qa:full` | `qa:fast`，`qa:test`，`qa:e2e`，`qa:audit` と短時間の性能試験 |
| `mise run qa:external` | Quarto と標準 RTen モデルを使う検証 |
| `mise run fmt` | Rust，Python，Nushell，TOML，YAML，Nix を整形して書き戻す |
| `mise run build` | 既定の 11 パッケージをホスト向けにリリースビルド |
| `./scripts/dev.nu check` | ディスプレイを使わず，Nix 内でツール，SQLite，描画ライブラリ，日本語フォント，WSL 用ドライバー定義を検査 |

### 操作マニュアルと画面例を更新する

操作や配布方法を変えたときは，[README](../README.md) と [マニュアル一覧](README.md) の該当する手順から，変更後の画面にたどり着けるか確認します。同じ版の文書には相対リンクを使い，廃止した機能の説明には当時のタグを指定します。[設計と試験の記録](internal/README.md)には検証時点の条件と結果を残します。

画面例には架空の文献，原稿，保存先を使います。[画面試験](#実際のウィンドウで一連の操作を検査する)と同じく，普段使うライブラリと設定から分けてください。[画像フォルダー](images)に保存し，操作の結果が伝わる代替テキストを付けます。

v0.13.0 の画面例は，公開した Linux 版を日本語で起動し，[仮想画面と一時ホーム](../crates/scrinium-e2e/src/driver.rs)で撮影しました。撮り直すときは，次の点を確認してください。

1. [配布ファイルの照合](installation-ja.md#linux)を済ませ，画面と説明で同じ版を使います。ライブラリ，設定，クリップボードは試験用に分けます。
2. [入門手順](getting-started-ja.md)で文献を登録し，その場で発行された ID を原稿にコピーします。文献名，件数，選択中のタブ，ダイアログの決定ボタンを画像と照合します。
3. 文書内で参照する画像を更新し，個人名や実際の保存場所が写っていないことを確認します。`nu --no-config-file tests/quality/test_documentation.nu` でリンク，画像形式，見本の引用を検査し，`mise run qa:fast` で表記を確認します。

### yomiyasu で文書を検査する

標準シェルとデスクトップ用シェルのどちらでも Nix の Python 3（`python`，`python3`）が使えます。`mise run qa:fast` とコミット前のフックは [同梱の yomiyasu リンター](../.agents/skills/yomiyasu/scripts/yomiyasu_lint.py) で文書を検査します。

| コマンド | 用途 |
| --- | --- |
| `mise run yomiyasu` | `mise run lint:yomiyasu` の短縮形。ファイルごとに指摘の件数を表示 |
| `mise run yomiyasu -- --list` | 検査対象のファイルだけを一覧表示 |
| `mise run yomiyasu -- --details` | 警告や参考情報を含む指摘を行番号付きで表示 |

`docs/internal/` 以下の調査資料や実装メモは yomiyasu の対象から外しています。`mise run qa:docs` では内部資料も含めてリンク切れと画像の破損を確認します。

対象の拡張子と除外パターンは [`qa/yomiyasu.toml`](../qa/yomiyasu.toml) の `extensions` と `exclude` で変更できます。初期設定では `.md`，`.markdown`，`.txt` を対象とし，エージェントのスキル，`target` などの生成物，`local` を除外します。隠しファイルと隠しディレクトリは検索せず，シンボリックリンクもたどりません。

たとえば `exclude` に `"export"` を追加すると，どの階層でも同名のディレクトリを除外できます。`docs/export` 以下だけを除くには `"docs/export/**"` を指定してください。

初期設定の `fail_on = "error"` では警告だけなら QA は成功します。警告でも QA を失敗させるには `fail_on = "warn"` に変更してください。

## デスクトップ版を起動して検査する

Linux または WSLg で `./scripts/dev.nu desktop` を開き，`mise run library` で起動します。前回のライブラリを開く設定が有効なら，履歴の先頭を開きます。履歴が空で旧版の `local/scrinium.sqlite3` があれば，そのファイルを使います。新規作成や既存ファイルの選択については[ライブラリの管理](settings-ja.md#初めて使うとき)を参照してください。

初回のビルドでは，対象の OS でライセンス一覧の生成に必要な依存関係を取得します。一覧の生成中はネットワークを使いません。GUI のビルドや試験を Cargo から直接実行する場合は，初回と依存関係の変更後に `mise run library:prepare` を実行してください。

普段のデータと設定に影響を与えずに試すには，デスクトップ用シェルで `nu` を起動し，次のコマンドを実行します。以下のパスは Cargo の出力先を変更していない場合の例です。

```nu
mise run library:build
let sample = mktemp --directory | str trim | path expand
with-env { SCRINIUM_CONFIG_DIR: ($sample | path join config) } {
    target/debug/scrinium-bib ($sample | path join library.sqlite3)
    target/debug/scrinium-bib --open-existing ($sample | path join library.sqlite3)
}
```

1 回目の起動で[操作ガイド](library-guide-ja.md)に従って文献を登録し，アプリを閉じます。2 回目は `--open-existing` で同じライブラリを開き，検索結果を確認します。試験中のファイルは `$sample` の一時ディレクトリに残ります。

デスクトップ用シェルの `mise run library:check` は GUI の Rust テストと Clippy を実行します。`reference-pdf` の描画，文字選択，検索のテストと Clippy だけを実行するには `mise run pdf:check` を使います。GUI のメインバイナリの Rust テストだけを試す場合は次のコマンドを実行してください。

```sh
cargo nextest run --locked -p scrinium-bib --features library --bin scrinium-bib
```

### 実際のウィンドウで一連の操作を検査する

`./scripts/dev.nu desktop` のシェルで `mise run library:e2e` を実行してください。GitHub Actions の Build でも同じ検査を行います。テストはアプリをビルドし，Linux の仮想画面（Xvfb）とソフトウェア描画（Lavapipe）を使って起動します。普段のライブラリ，設定，クリップボードは使いません。

既定では `library` と `manuscripts` を並列に実行します。各系統は専用の仮想画面と一時ホームを使います。文献登録から引用リスト，バックアップと復元までの操作は，同じライブラリで順番に行います。独立した原稿プレビューや外観の変更はもう一方の画面で進めます。

負荷が高いときや失敗を切り分けるときは，次のコマンドで同じ 2 系統を順に実行します。

```nu
with-env {SCRINIUM_E2E_JOBS: "1"} { mise run library:e2e }
```

`E2E suite=` は系統ごとの所要時間，`E2E jobs=` はビルドを除く全体の経過時間を秒で示します。片方が失敗しても両方の結果を集め，タスクを失敗として終了します。最初に表示する `target/e2e/jobs-…/` に各系統のログを残します。アプリの操作中に例外が起きると，終了前に仮想画面の画像も保存します。Actions で失敗した場合は `e2e-failure-…` から 7 日間ダウンロードできます。

Build を手動で起動し，`compare_e2e` を有効にすると，標準の 2 並列に加え，同じランナーで直列の画面試験も行えます。

| シナリオ | 確認すること |
| --- | --- |
| [登録と検索](../crates/scrinium-e2e/src/pages.rs) | 架空の文献を 2 件登録し，アプリを終了します。再起動後にそれぞれの表題で検索し，コピーした引用キーと照合します。 |
| [研究プロジェクト](../crates/scrinium-e2e/src/pages/research.rs) | 文献の参加，採否，独自項目の追加と表・ボード・比較表の値を確認します。 |
| [PDF 本文と根拠](../crates/scrinium-e2e/src/pages/research/extraction.rs) | 本文の検索から該当ページに移動し，値と引用箇所を保存します。PDF 差し替え後の再確認も試します。 |
| [選別](../crates/scrinium-e2e/src/pages/research/review.rs)・[測定値とバイアス](../crates/scrinium-e2e/src/pages/research/screening.rs) | 重複と PRISMA 集計，群別の測定値と評価の記録を確認します。 |
| [検索と推薦](../crates/scrinium-e2e/src/pages/research/screening.rs)・[研究分析](../crates/scrinium-e2e/src/pages/research/analysis.rs) | 検索範囲の切り替え，分析結果とテーマの保存を確認します。 |
| [保存ビュー](../crates/scrinium-e2e/src/pages/library.rs) | 表題列の幅変更と並べ替えを区別し，逆順と Ctrl+0 を試します。PDF 条件と並び順を保存して再起動後の結果を確かめます。 |
| [文献詳細の出力](../crates/scrinium-e2e/src/pages/output.rs) | NLM と APA の本文引用と参考文献をコピーして照合します。行を続けて選んだときの表示と右クリックでのタブ切り替えも確認します。 |
| [サイドバー](../crates/scrinium-e2e/src/pages/sidebar.rs) | タグの作成，割り当て，改名，移動と名前順への復帰を試します。再起動後に折りたたんだ状態でも順番を確認します。 |
| [引用リストと書き出し](../crates/scrinium-e2e/src/pages/writing.rs) | 引用順，再引用とページ指定を確認し，保存したリストからプロジェクトへの転送，CSL JSON の内容，上書きの拒否を調べます。 |
| [執筆先と引用のコピー](../crates/scrinium-e2e/src/pages/projects.rs) | Quarto 書誌の作成，既存の BibTeX への追記，外部編集時の保護，[本文との照合](../crates/scrinium-e2e/src/pages/projects/scan.rs)を試します。DOCX と ODT は登録，再起動，引用コピーの前後で原稿が変わらないことを確認します。 |
| [DOCX](../crates/scrinium-e2e/src/documents/manuscripts.rs) と [ODT](../crates/scrinium-e2e/src/documents/manuscripts.rs) | 保存後のプレビュー更新，未登録キーの診断と修正，繰り返した引用の文献一覧，整形済みファイルと PDF の内容を確認します。 |
| [OSS ライセンス](../crates/scrinium-e2e/src/pages/settings.rs) | 本体，引用スタイル，PDF フォントの権利表示を読み取ります。 |
| [バックアップと復元](../crates/scrinium-e2e/src/pages/recovery.rs) | 完全バックアップを作り，空でない復元先の拒否と別フォルダーへの復元を確認します。元の DB，設定，PDF を退避した上で，復元した保存ビューと引用リストを開き，添付と再生成した書誌をバイト単位で照合します。登録した元の出力先だけが書誌訂正に追随することも確かめます。 |
| [画面のフォント](../crates/scrinium-e2e/src/pages/settings.rs) | 書体を検索して見本を確認し，取消と保存を試します。見出しの描画を変更前後と再起動後で比較し，未導入の書体を指定したときの表示も確認します。 |
| [配色](../crates/scrinium-e2e/src/pages/settings.rs) | ダークの選択を取り消した場合と保存した場合を比較し，再起動後の配色とライトへの復帰を確認します。 |

ウィンドウの操作には描画領域 1,600 × 890 px とデスクトップ用シェルのフォントを使います。画面構成を変更したときは，失敗した操作に対応する位置と待機条件を確認してください。Windows の日本語入力，表示倍率や GPU の違いは対象の実機で確認します。

### 配布候補で実モデルを検査する

Fast とローカルの Full はモデルをダウンロードしません。GitHub Actions の Full では，外部資産の検査で標準モデルを取得し，製品テストと同じ 4 パッケージを指定してコンパイル結果を再利用します。

手元で配布候補だけを検査する場合は，[標準モデルの配置手順](installation-ja.md)に従い，モデルのディレクトリと，検査対象として自分でビルドした実行ファイルを絶対パスで指定します。Linux では次のように実行します。

```bash
SCRINIUM_TEST_RTEN=/path/to/e5 SCRINIUM_RTEN_CANDIDATE=/path/to/scrinium-bib mise run library:verify-model
```

Windows では同じ環境変数を設定し，実行ファイルに `scrinium-bib.exe` を指定します。テストから実際に実行するため，信頼できるビルドだけを指定してください。実行ファイル，model.onnx，tokenizer.json のいずれかを読み込めない場合は失敗します。

テスト用サービスが一時 DB で 4 報を登録し，指定した実行ファイルを推論プロセスとして起動します。試行，有効化，統合検索，推論プロセスの終了と再起動，再検索の順に確認します。意味検索を実行できたか，索引が再利用されたか，順位が一致するかを検査し，モデルの版と件数を出力します。GUI 自体の起動と終了は別の E2E で確認します。

もう1件の試験では，手元のソースからビルドした RTen の推論処理に同じ文字列を2回渡します。384次元の結果が一致することと，1件ずつ処理する設定で複数件の要求を拒否することを確認します。どちらかの試験が見つからない場合も失敗します。モデルを指定しない通常のテストの成功件数から，実推論の成否は判断できません。

### Quarto で文献の対応を確認する

[Quarto CLI](https://quarto.org/docs/get-started/) を用意し，`mise run test:quarto` を実行します。PATH にない場合は `QUARTO_BIN` に実行ファイルの絶対パスを指定してください。通常のビルドや書誌ファイルの保存に Quarto は不要です。

[検証用の原稿](../tests/fixtures/smoke.qmd)と Rust が生成した CSL JSON，BibLaTeX，BibTeX を使います。書誌の訂正前後で HTML と DOCX を生成し，本文 3 か所の延べ 4 引用と，文献表 3 件の対応を調べます。試験に使うのは架空の文献です。

[Quarto 2](https://github.com/quarto-dev/q2/releases) で固定 ID と日本語の引用ラベルを検証するには，`q2` と DOCX 用の Pandoc を用意します。`cargo build --locked -p reference-citation --example quarto_fixture` の後に `cargo run --locked -p scrinium-e2e --bin desktop-qa -- quarto target/debug/examples/quarto_fixture --q2` を実行します。必要なら環境変数 `Q2_BIN` に実行ファイルの絶対パスを指定します。日本語キーを含む見本文献を 3 形式で出力し，訂正前後の HTML と DOCX で，本文の 4 箇所のリンクと文献表の 3 件を照合します。同梱の Lua で，ラベルの異なる引用 3 箇所から文献表 2 件になることも確認します。確認した組み合わせは q2 2.0.56 と Pandoc 3.15 です。

Pandoc の citeproc を直接試す場合は，`cargo build --locked -p reference-citation --example quarto_fixture` の後に `cargo run --locked -p scrinium-e2e --bin desktop-qa -- quarto target/debug/examples/quarto_fixture --pandoc` を実行します。

### 識別子の問い合わせを確認する

通常のテストは固定した応答で，識別子の不一致，応答サイズ，重複の検出，確認前の DB への書込がないことを検査します。公開された識別子で Crossref と PubMed への実際の通信を試すには，デスクトップ用シェルで次を実行します。

```nu
with-env {SCRINIUM_TEST_LOOKUP: "1"} {
    cargo nextest run --locked -p reference-runtime --lib --no-tests fail opt_in_live_lookup
}
```

## 性能とリソースの寿命を検査する

公開結果の解釈，メモリ増加の切り分け，基準値の収集は[パフォーマンス測定ガイド](performance-ja.md)にまとめています。

Linux のデスクトップ用 Nix シェルを使います。日本語フォント，Xvfb，ソフトウェア描画の設定は画面 E2E と共通です。割当て検査は Linux の glibc と C コンパイラを使います。作業中の文書や学習済みモデルは不要です。比較するときは別のビルドやベンチマークを止めてください。

| コマンド | 確認する範囲 |
|---|---|
| `mise run perf:quick` | 設定，研究プロジェクト，PDF を各 4 回操作。PR と main の短い検査 |
| `mise run perf:lifecycle` | 同じ短縮試験をローカルで再現。専用ワーカーと購読の解放を確認 |
| `mise run perf:memory` | 上記 3 画面と文献編集・取込，DOCX，ODT を各 16 回。最後に各 60 秒待機 |
| `mise run perf:manuscripts` | 同じプロセスで異なる 5 原稿の比較画面を開き，個別の表示内容と解放を照合 |
| `mise run perf:standard` | memory，検索，画面応答，引用整形，PDF 分析，推論制御 |
| `mise run perf:allocation` | 合成文献 1,000 件の CLI 子プロセスで累積・最大・終了時の割当てを比較 |
| `mise run perf:stress` | 取込中断，復元，詳細・偏りデータ，ワーカー停止からの回復 |
| `mise run perf:soak` | 同一プロセスで 120 分間，操作と待機を観測 |
| `mise run perf:weekly` | stress，allocation，soak を順に実行 |
| `mise run perf:diagnose` | 待機対照，選択画面を 32 回，CLI の割当て検査 |
| `mise run perf:report` | 最新の一時結果を再検証して集計 |

```nu
mise run perf:quick
with-env { SCRINIUM_PERF_CASE: "L03" } { mise run perf:diagnose }
mise run perf:report
```

既定の出力先は `target/performance` です。`SCRINIUM_PERF_OUT` で変更したときは，集計時にも同じ値を指定します。`latest.json` の `run` が示すディレクトリにケース別の生データと `summary.json` が残ります。完走前に停止しても，集計時に不足分を確認できます。

Actions では **Performance → Run workflow** から実行します。画面だけを絞り込む場合は `diagnose` と `L01`（設定），`L02`（研究），`L03`（PDF），`M01`（原稿 2 形式），`M02`（編集・取込）の組を選択します。結果はジョブのサマリーと `PERF_RESULT` 行で確認します。比較条件，基準値の更新，実測と未確認項目は[性能 QA の記録](internal/plans/performance-qa-ja.md)を参照してください。

## Linux と Windows の x64 版をビルドする

Linux または WSL2 の標準シェルで次のタスクを実行すると，Nix の `cross` シェルに切り替えてリリースビルドを行います。初回はツールチェーンの取得にネットワーク接続が必要です。繰り返しビルドするときは，先に `./scripts/dev.nu cross` でシェルを開いておくと，毎回の切り替えを省けます。

| コマンド | 実行ファイル |
| --- | --- |
| `mise run build:linux` | `target/x86_64-unknown-linux-musl/release/reference-cli` |
| `mise run build:windows` | `target/x86_64-pc-windows-gnu/release/reference-cli.exe` |
| `mise run library:build:linux` | `target/x86_64-unknown-linux-gnu/release/scrinium-bib` |
| `mise run library:build:windows` | `target/x86_64-pc-windows-gnu/release/scrinium-bib.exe` |

**配布には [cargo-dist による検証済みアーカイブ](distribution-ja.md#開発環境で検証する) を使ってください。** 配布対象は GUI の実行ファイル 1 個です。PDF の閲覧や原稿のページ表示，PDF 出力には，同じ実行ファイルを別プロセスで起動します。フォントが埋め込まれていない日本語の PDF には，OS にインストールされた日本語フォントを使います。`reference-cli` は開発用に残してあり，`mise run perf:library` で性能を計測できます。

Linux 版のリンカーは [mold](https://github.com/rui314/mold#verify-that-you-are-using-mold) です。CLI は musl と SQLite を含めて完全静的リンクにし，`readelf` で動的ローダーと共有ライブラリへの依存がないことを確認します。

上表の開発向け Linux GUI は GPUI が実行時に描画ライブラリを読み込むため，glibc などを動的にリンクします。実行には Nix ストア内の動的ローダーと共有ライブラリが必要です。ビルドした環境で `./scripts/dev.nu desktop` を開き，表の実行ファイルを起動してください。

[配布用の `mise run dist:linux`](distribution-ja.md) はシステムのローダーを使い，Nix ストアへの実行時依存がないことを検査します。Windows 向けの ZIP は `mise run dist:windows` で作成できます。

Windows 版は [mold が Windows の実行形式に対応していない](https://github.com/rui314/mold/discussions/1469)ため，MinGW-w64 を使います。SQLite と MinGW のランタイムは静的にリンクします。`msvcrt.dll` など Windows 標準の DLL は必要です。ビルド後に `objdump` で直接参照する DLL を調べ，[許可したシステム DLL](../scripts/build/windows-imports.nu) 以外を検出するとタスクは失敗します。GUI 用の Direct3D 11 シェーダーは，GPUI に付属するソースから `vkd3d-compiler` で生成します。

## WSLg・Linux で描画を試す

WSL2 では Windows 側の GPU ドライバーと WSLg を用意します。[Microsoft の WSLg 手順](https://learn.microsoft.com/ja-jp/windows/wsl/tutorials/gui-apps) と [GPUI の Linux 向け手順](https://gpui.rs/docs/platforms/linux/) を参照してください。direnv でデスクトップ用の環境を有効にしている場合は，次の 1 行目を省略できます。

```sh
./scripts/dev.nu desktop
mise run setup:desktop
mise run gpu:gpui
```

[描画診断とデスクトップ版](../crates/scrinium-bib/Cargo.toml)は同じパッケージの別々のバイナリです。`mise run library` はアプリ本体を起動します。`mise run gpu:gpui` は既定の機能を外し，診断用の `scrinium-gpui-probe` を起動します。初回は依存の取得にネットワークが必要です。メモリが足りない場合は `CARGO_BUILD_JOBS=4 mise run gpu:gpui` で並列数を抑えてください。起動後は日本語を含む小さなウィンドウを約 1 秒表示し，端末に GPUI が選んだデバイスを出力します。`software = true` は CPU 描画です。デバイス情報を取得できない場合は GPU 利用を未確認とします。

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

`cargo-nextest` が未導入の場合は `cargo install --locked cargo-nextest` でインストールします。次の 1 行目でバージョンを確認してから，既定の 11 パッケージの検査と描画診断を実行します。

```powershell
cargo nextest --version
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo nextest run --locked
cargo test --locked --doc
cargo run --locked -p scrinium-bib --no-default-features --features probe --bin scrinium-gpui-probe
```

Windows ネイティブでの GPU・IME の確認は別途行います。WSL2 での描画結果と未検証項目は[開発環境の検証記録](internal/reviews/environment.md)にまとめています。

## 原稿ファイルを検証する

[執筆手順](writing-ja.md#保存した-docx-と-odt-を整形する) · [開発計画](internal/plans/v0.10.x-plan-ja.md) · [DOCX 往復試験](internal/reviews/docx-25-results-ja.md) · [本文プレビューと WordCraft の組版](internal/reviews/docx-27-preview-ja.md)

`cargo nextest run --locked -p reference-word-docx` で仮引用の解析と書き出しを検査します。`mise run library:e2e` は仮想画面で DOCX と ODT のプロジェクトの登録，再起動，引用のコピー，未解決キーの修正とプレビューの更新を試します。[独立した XML 検査](../crates/scrinium-e2e/src/documents/manuscripts.rs) は，デバッグ版が出力した 3 形式の表示，引用順，識別情報とフィールドのロックを確認します。さらに，幅 540 と 400 ピクセルのウィンドウでページの初期表示，倍率変更，設定と出力の開閉を確認します。元の幅に戻し，本文のリンクから文献詳細を開いて文献一覧も確認します。仮引用が壊れた原稿への差し替え，診断から本文への移動，修正後の自動更新も検査します。PDF は Hayro で読み直し，日本語の本文と文献の重複を確認します。これらの検査に Office は不要です。

[ODT の検査](../crates/scrinium-e2e/src/documents/manuscripts.rs)では，書式で分かれた仮引用，未登録キー，重複しない文献一覧，PDF からの文字抽出と，元の原稿が変わらないことを確認します。デスクトップ開発シェルで次のコマンドを実行できます。

```sh
mise run library:build
cargo run --locked -p scrinium-e2e --bin desktop-qa -- publish-odt target/debug/scrinium-bib
```

LibreOffice がある場合は次の追加試験で，Writer が作成した DOCX と ODT を処理し，各形式を再度 Writer で開きます。試験専用の一時プロファイルを使用します。必要に応じて最後の引数に `soffice` のパスを指定してください。

```sh
mise run library:build
cargo run --locked -p scrinium-e2e --bin desktop-qa -- writer-docx target/debug/scrinium-bib
cargo run --locked -p scrinium-e2e --bin desktop-qa -- writer-odt target/debug/scrinium-bib soffice
```

### 原稿のページ更新を計測する

[プレビューの開発計画と計測条件](internal/plans/v0.10.x-plan-ja.md)を参照してください。`mise run library:check` は文字位置，段組み，図表，数式，脚注，フォント，ページの優先順，履歴の読み込みを調べます。`mise run library:e2e` では仮想画面を使い，本文とページからの文献参照，文字のコピー，未登録キーの診断，検索，保存後の再描画，ウィンドウを開き直したときの位置復元を確認します。

Linux のデスクトップ開発シェルで次のコマンドを実行します。合成原稿を使うため，Word，LibreOffice，既存のライブラリは不要です。

```sh
mise run library:build
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-preview target/debug/scrinium-bib
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-preview target/debug/scrinium-bib --odt
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-screen target/debug/scrinium-bib
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-screen target/debug/scrinium-bib --odt
```

- [描画プロセス](../crates/scrinium-e2e/src/perf/word_preview.rs) は，既定で DOCX，`--odt` を付けると ODT を読み込みます。起動から最初のページの画像が届くまでの時間と，同じ版の再描画時間を測ります。`--full-resolution` で高解像度を選べます。ここには引用スタイルの処理や GPUI の描画時間は含まれません。
- [画面の計測](../crates/scrinium-e2e/src/perf.rs) は同じ内容の DOCX と ODT（`--odt`）を使います。仮想画面に幅 540 ピクセルのウィンドウを開き，10 ページと 100 ページの原稿をそれぞれ計測します。原稿を置き換えてから最初のページの文字が変わるまで，読み込み済みのページへの移動，100% 表示への変更を既定で各 3 回測ります。`--saves 30` は置き換えだけを各 30 回に増やします。表示までの時間は入力と画面の検出を含む上限値です。JSON には各回の値，中央値，p95（30 回なら小さい順に 29 番目）をミリ秒で記録します。
- メモリの単位は MiB です。ライブラリだけの状態（`library_anon_mib`），表示後の待機中（`idle_anon_mib`），最後の保存が反映された直後（`updated_anon_mib`），隣のページを読み込んだ後（`preview_anon_mib`），プレビューを閉じて 1 秒後（`closed_anon_mib`）に，アプリと直接の子プロセスの `RssAnon` を合計します。更新中の `saving_app_anon_mib` は計測負荷を抑えるため本体だけを約 50 ミリ秒ごとに読み取った最大値です。これらの値は GPU メモリを含まず，瞬間的なピークを捉えられないことがあります。
- 配布候補の実行ファイルを測るときは，`word-preview` または `word-screen` の直後にそのパスを指定します。画面の計測にはさらに `--fixture-binary target/debug/scrinium-bib` を指定します。試験用の執筆先を作るコマンドはデバッグ版にだけ含まれます。比較時は他のビルドを止め，画面幅，フォント，ビルド種別を揃えます。

上の手順でデバッグ版を用意すると，次のコマンドでリリース版を計測できます。

```sh
cargo build --locked --release -p scrinium-bib --features library --bin scrinium-bib
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-preview target/release/scrinium-bib
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-preview target/release/scrinium-bib --odt
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-screen target/release/scrinium-bib --fixture-binary target/debug/scrinium-bib --saves 30
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-screen target/release/scrinium-bib --fixture-binary target/debug/scrinium-bib --saves 30 --odt
```

### Windows 配布版の起動とメモリを確認する

GitHub Actions の Windows ジョブでは [起動試験](../crates/scrinium-e2e/src/distribution/windows.rs) が ZIP 内のアプリで一時ライブラリを新規作成し，終了後に開き直します。どちらもウィンドウを確認してサイズを変更し，終了後は SQLite の整合性を検査します。起動直後，サイズ変更中，待機時の各段階について，ワーキングセットの中央値と観測中の最大プライベートコミット量をログに残します。ワーキングセットには共有ページも含みます。短時間の空ライブラリでの観測なので，通常使用時の Private Working Set の目標値や，メモリリークの判定には使いません。

### 原稿プレビューのメモリを調べる

[配布版での測定例](internal/research/memory-37-ja.md)に，DOCX と ODT を開閉したときの常駐量，使用中のヒープ，解放済み領域を掲載しています。

Windows の通常時は，一覧・詳細を表示して 60 秒間の Private Working Set を集計します。中央値の目安は 250 MB です。ピーク値と補助プロセスの内訳も残します。[Windows での測定方法](internal/reviews/library-results-ja.md)を参照してください。

Linux ではデスクトップ用の Nix シェルで実行します。前節の手順でデバッグ版と計測する配布版を用意します。次の 2 条件を，DOCX と，末尾に `--odt` を付けた ODT で繰り返します。

```nu
let binary = 'target/release/scrinium-bib'
let fixture = 'target/debug/scrinium-bib'
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-screen $binary --fixture-binary $fixture --pages 100 --saves 1 --cycles 32 --idle 60
cargo run --locked -p scrinium-e2e --bin desktop-qa -- perf word-screen $binary --fixture-binary $fixture --pages 100 --saves 1 --cycles 32 --idle 60 --allocator-control
```

`app_after_each_close_mib` は各回の終了 1 秒後の本体の匿名メモリ，`children_after_each_close` は子プロセス数です。最後の待機後も別に記録します。16 回以上のとき，最初の 4 分の 1 を除き，残る 3 区間の本体の中央値を比較します。差の幅が 2 MiB 以内を `stable`，それを超えて連続して増える場合を `growing`，その他を `variable` とします。回数不足や欠測は `insufficient` です。小さな増加も長い反復で確認してください。

`--allocator-control` は試験中だけ glibc のアリーナを 2 個までとし，解放と個別マッピングの閾値を 128 KiB に固定します。配布時の設定は変えません。常駐量の差は解放済み領域を含みます。増加が続くときは，子プロセスの残留と，ヒープ計測で使用中の割当てが増え続けるかを別々に確認します。プロセスの常駐量だけでリークの有無は断定できません。

### 保存した Word 原稿を比較する

`mise run test:docx` は Office に依存しない試験を実行します。旧試験版で問題になった，引用が A → B → A のときに文献一覧が 3 件になるケースも検査します。[書き出しの比較試験](../crates/scrinium-e2e/src/documents/manuscripts.rs)では，整形済み原稿を Word 標準版として複製し，原稿の部品と照合します。

```sh
mise run library:build
cargo run --locked -p scrinium-e2e --bin desktop-qa -- native-docx target/debug/scrinium-bib
```

Windows の COM 試作は v0.9.0 で終了しました。[登録解除の手順](distribution-ja.md#旧試験版の-word-アドインを解除する)と[旧試験の記録](internal/reviews/word-21-results-ja.md)を参照してください。DOCX の処理は Windows と Linux で共通です。

### 独自形式の保持を別の文書で調べる

次のコマンドは架空の資料と引用だけを含む DOCX を新規作成します。既存ファイルには上書きしません。Word 標準の引用を試す文書とは分けます。

```sh
cargo run --locked -p scrinium-e2e --bin desktop-qa -- write-ooxml trial.docx
cargo run --locked -p scrinium-e2e --bin desktop-qa -- check-ooxml trial.docx
```

実機試験では別名で保存した複製を `check-ooxml` に渡します。引用をコピーして貼り付けた状態では識別子の重複を検出し，元に戻して保存した複製では対応が復元されるかを確認します。検査対象はこの試験用データに限ります。

## OSS ライセンスの更新

Linux 配布版の検査方法は[配布手順](distribution-ja.md#リリースを公開する)と[リンク方式の比較](internal/research/linux-29-runtime-ja.md)を参照してください。キーボード処理に使うライブラリの権利表示は [third_party/licenses](../third_party/licenses/) から Linux 版に取り込みます。

GUI のビルド時に [notices.py](../crates/scrinium-bib/notices.py) が，対象 OS の Cargo 依存関係をオフラインで読み，権利表示を圧縮して実行ファイルに組み込みます。GUI を起動せずに `scrinium-bib --licenses-json` の標準出力からも取得できます。

`mise run dist:plan` は[権利表示のテスト](../tests/release/test_notices.py)と引用スタイルの帰属表示の照合を行います。配布候補では[実行ファイルからの読み出し](distribution-ja.md#実行ファイル単体で検査する)も確認します。

- WordCraft と craft-libs の更新時は，[デスクトップ版](../crates/scrinium-bib/Cargo.toml)と[ローカルのサービス](../crates/reference-runtime/Cargo.toml)で固定したリビジョンと `notices.py` の `WORKSPACES` を照合します。両プロジェクトのライセンスと `NOTICE`，WordCraft の同梱フォント 4 系統の OFL，krilla のライセンスと ICC プロファイルの表示を確認します。
- 本体の `LICENSE` と CSL の `NOTICE.txt` を収録します。Hayro を更新するときは，各クレートのライセンスに加えて，Foxit 標準フォント，Adobe CMap，ICC プロファイルの出典と権利表示を確認します。Kurbo 由来のコードや PDF.js，Apache PDFBox，OpenJPEG からの移植部分の表示も見直し，[権利表示のテスト](../tests/release/test_notices.py)と[配布物の検査](../crates/scrinium-e2e/src/distribution/mod.rs)を更新します。
- Rust の通常依存をたどり，ビルド専用と手続きマクロを除きます。各クレートのルートにあるライセンス，権利表示，manifest で指定したファイルを収録します。本文が見つからない場合は [supplemental.json](../crates/scrinium-bib/supplemental.json) の同名・同版の記録を使います。登録がなければビルドが失敗するので，公開元の該当版の原文と URL を確認して追加します。
- MPL 2.0 の第 3.2 条に対応するため，`option-ext` はライセンスに加えて同じ版のソース，元の Cargo マニフェスト，配布元の URL を収録します。更新時はソースの構成を再確認します。
- `mac 0.1.1` と `seahash 4.1.0` には個別の本文が含まれません。Cargo の著者情報と SPDX の標準文であることを明記しています。依存の更新時は個別の著作権表示，内部に同梱された別のソフトウェア，フォント等の追加条件も確認します。
