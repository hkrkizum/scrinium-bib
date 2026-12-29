# 配布版の入手とリリース

## アプリを起動する

[GitHub Releases](https://github.com/hkrkizum/scrinium-bib/releases) から，利用する OS のアーカイブと同名の `.sha256` を取得します。リリース前のビルドは [Actions の Build](https://github.com/hkrkizum/scrinium-bib/actions/workflows/build.yml) で，成功した `main` の実行を選び，Artifacts からダウンロードできます。Actions が出力する外側の ZIP を先に展開してください。

| 対象 | Actions の成果物 | 配布ファイル |
| --- | --- | --- |
| Windows 11 x64 | `scrinium-bib-windows-x64` | `scrinium-bib-x86_64-pc-windows-gnu.zip` |
| Ubuntu 24.04 x64 | `scrinium-bib-linux-x64` | `scrinium-bib-x86_64-unknown-linux-gnu.tar.gz` |
| [LibreOffice Writer 連携](writer-ja.md)（Linux，任意） | `scrinium-bib-linux-x64` | `ScriniumWriter.oxt` |

**v0.5.3 以降のアーカイブに含まれるファイルは，Windows では `scrinium-bib.exe`，Linux では `scrinium-bib` の 1 個です。** 展開後はこのファイルだけを好きな場所に移して起動できます。PDF ビューア，出力スタイル，言語データはアプリに組み込まれ，初回からオフラインで使えます。ライブラリや添付 PDF の保存場所は[設定](settings-ja.md)で管理します。

本体と第三者のソフトウェアやデータの権利表示も実行ファイルに収録しています。[「ライブラリ」→「OSSライセンス」](library-guide-ja.md#oss-ライセンスを確認する)で検索できます。実行ファイルに `--licenses-json` を付けて起動すると，一覧を JSON 形式で標準出力に書き出します。

「OSSライセンス」で `option-ext` を検索すると，MPL 2.0 の対象となるこのライブラリのソースと[配布元](https://crates.io/api/v1/crates/option-ext/0.2.0/download)も確認できます。

### v0.8.0 からの更新

本体を終了し，新版の実行ファイルに入れ替えます。[Word の執筆先](writing-ja.md#保存した-docx-を整形する)は本体だけで利用できます。COM アドインの登録は不要です。Linux で LibreOffice Writer から直接引用を挿入する場合は，[拡張機能](writer-ja.md#更新と削除)も同じ版に更新してください。

### 旧試験版の Word アドインを解除する

**過去に試験版のアドインを登録した方だけ**，当時のファイルを移動・削除する前に次の操作を行ってください。v0.9.0 は登録済みのアドインを自動では削除しません。通常配布版だけを使っていた方は操作不要です。

1. Word の「ファイル」→「オプション」→「アドイン」で「COM アドイン」を開き，「Scrinium Word Probe」のチェックを外します。作業中の文書を保存し，Word を終了します。
2. 登録に使った試験版の Scrinium Bib で「設定」→「PDF と引用」→「Microsoft Word 連携」→「登録を解除」を選びます。手動で DLL を登録した場合は，当時のフォルダーで同じユーザーとして `.\word-registration.exe unregister` を実行します。
3. 解除を確認してから，試験版のファイルを片付けます。DLL の位置や登録内容が一致しない場合は無理に削除せず，登録した版と場所を確認してください。

旧試験版で作成した原稿は[整形済みの原稿を開く](writing-ja.md#整形済みの原稿を開く)から確認できます。新しい原稿では「執筆先」から Word 原稿を登録してください。

### v0.7.4 からの更新

本体を終了して新版に入れ替えます。Linux で Writer から引用を挿入する場合は，同じ版の拡張機能と Python UNO を[導入](writer-ja.md)してください。拡張機能を使わない場合は，本体だけでこれまでどおり文献管理や Quarto での執筆を続けられます。

### v0.6.6 からの更新

旧版を終了し，新版を展開して起動します。これまでの「原稿」は「引用リスト」から開いて編集できます。上部の「ショートカット」で画面ごとのキー操作を確認できます。

Quarto の執筆には，上部の「執筆先」から[プロジェクトを作成](writing-ja.md#quarto-の執筆先を設定する)します。すでに書誌がある場合は「既存の書誌から開始…」を選びます。文献一覧で Ctrl+Shift+C を押すと，指定した書誌に文献を追加して引用をコピーします。Ctrl+C では書誌を更新しません。

端末に保存した執筆先の設定や原稿ファイル，書誌ファイルはライブラリのバックアップに含まれません。原稿と書誌は一緒に保管してください。

### v0.6.5 からの更新

旧版を終了し，v0.6.6 を展開して起動します。これまでのライブラリと設定を引き続き使えます。バックアップと復元は画面上部の「取込」の隣に移りました。「バックアップ」を開くと，現在のデータベース，自動保存先，前回の完全保存先を確認できます。

**日本語の引用キーを使っている方へ**　登録済みのキーは変わりません。Quarto 用の書誌出力と「引用をコピー」には英数字の別名を使います。既存の原稿では，元の書誌ファイルを残して新しい名前で書き出し，原稿の複製で本文の引用と `bibliography` を一緒に変更してください。[日本語文献を Quarto 2 で使う](writing-ja.md#日本語文献を-quarto-2-で使う)に手順と例があります。

### v0.5.3 からの更新

旧版を終了し，v0.6.5 の実行ファイルを展開して起動します。Windows 版と Linux 版のどちらでも，[保存した DOCX の整形](writing-ja.md#保存した-docx-を整形する)を利用できます。当時の COM アドインは試験版に限って提供していました。

### v0.5.2 からの更新

旧版を終了し，v0.5.3 を新しいフォルダーに展開して起動します。これまでのライブラリと設定をそのまま使えます。PDF ビューアには Hayro を採用しました。フォントを埋め込んでいない日本語の PDF では，OS の日本語フォントを使います。計測用の `reference-cli` は配布対象から外しました。

**v0.5.2 以前の配布版**に戻す可能性がある場合は，旧版をフォルダーごと保管してください。旧版で PDF を表示するには，同梱の `pdfium/` フォルダーが必要です。旧版を再配布する場合は同梱のライセンス文書をすべて残してください。

### v0.5.1 からの更新

v0.5.2 では，展開したアプリからこれまでのライブラリを開けます。更新前に[完全バックアップ](settings-ja.md#自動保存と完全バックアップ)を作成し，端末の `config.toml` も別に保管しておくと，旧版に戻す際に役立ちます。

v0.5.1 では，ダークモード，サイドバーの手動の並び順，複数列の並べ替えを含む設定を読み込めません。旧版を開く前に，[配色とサイドバーを元に戻す手順](settings-ja.md#画面の配色を変更する)と[保存ビューや引用リストの設定を戻す手順](writing-ja.md#保存場所と旧版に戻す手順)を確認してください。

### Windows

保存先で PowerShell を開いて実行します。チェックサムの不一致を検出すると展開前に停止します。署名証明書は使用していません。

```powershell
$zip = "scrinium-bib-x86_64-pc-windows-gnu.zip"
$expected = ((Get-Content "$zip.sha256" -Raw) -split "\s+")[0]
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) {
    throw "Checksum mismatch"
}
Expand-Archive $zip -DestinationPath .\scrinium-bib
.\scrinium-bib\scrinium-bib.exe
```

### Linux

GUI には X11 または Wayland，Vulkan 対応ドライバー，システムの共有ライブラリと日本語フォントを使います。Ubuntu 24.04 では次の例を参考にしてください。GPU ドライバーは利用する機器に合わせて選びます。

```sh
sudo apt-get install libxcb1 libxkbcommon0 libxkbcommon-x11-0 \
  libfontconfig1 libwayland-client0 libvulkan1 libegl1 fonts-noto-cjk
sha256sum --check scrinium-bib-x86_64-unknown-linux-gnu.tar.gz.sha256 &&
  tar -xzf scrinium-bib-x86_64-unknown-linux-gnu.tar.gz &&
  ./scrinium-bib-x86_64-unknown-linux-gnu/scrinium-bib
```

### アイコンを使う

Windows では GUI の実行ファイルに 16〜256 px のアイコンを埋め込んでいます。X11 ではウィンドウに画像を設定します。ショートカット用の [scrinium-bib.svg](../assets/scrinium-bib.svg) は必要に応じて実行ファイルの隣に保存してください。

Wayland のランチャーに登録する場合は，次の例の 2 つのパスを展開先の絶対パスに変更して，`~/.local/share/applications/scrinium-bib.desktop` に保存します。ファイル名をウィンドウのアプリ ID に合わせます。

```ini
[Desktop Entry]
Type=Application
Name=Scrinium Bib
Exec=/opt/scrinium-bib/scrinium-bib
Icon=/opt/scrinium-bib/scrinium-bib.svg
Categories=Office;Science;
Terminal=false
```

## 開発環境で検証する

[開発環境](development-ja.md#linuxwsl2-で開発を始める)に入ってから実行します。Linux 配布版の最終リンクにはホスト側の GCC と開発ライブラリが必要です。

```sh
sudo apt-get install build-essential libxcb1-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libfontconfig-dev libfreetype-dev
mise run dist:plan
mise run dist:windows
mise run dist:linux
```

[配布設定](../dist-workspace.toml)は，デスクトップアプリの配布物を定義します。Nix が提供する cargo-dist の `dist` コマンドから[ビルド処理](../scripts/build.nu)を呼び出し，GUI の実行ファイルだけをアーカイブに収めます。計測用の `reference-cli` は開発環境で `mise run perf:library` から実行できます。同じ作業ツリーでは配布タスクを順番に実行してください。

[パッケージ検査](../scripts/dist.nu)では `target/distrib/` のアーカイブを一時ディレクトリに展開し，SHA-256 と収録ファイルを確認します。Linux の GUI はシステムのローダーで動作します。Linux では展開直後に，Windows では Actions の Windows ランナーで，[実行ファイル単体での動作確認](../tests/test_distribution.py)を行います。合成 PDF を開き，ページ全体と拡大部分の描画，文字抽出，選択範囲の文字列，改行をまたぐ検索を確認します。

権利表示の検査では，実行ファイルから取り出した本体と CSL の本文を原文と照合します。Hayro，標準フォント，Adobe CMap，ICC プロファイルなどの権利表示も確認します。さらに `scrinium-bib --check-citation-styles` で，一時フォルダーを使って 6 系統の本文引用と参考文献を生成します。個人の設定やデータベースには触れません。GitHub が提供する Windows ランナーでは専用の検査を有効にして，日本語を含む標準テキストと，斜体・上付きの HTML を同時にクリップボードへ書き込み，両形式を読み戻します。

## リリースを公開する

[Build ワークフロー](../.github/workflows/build.yml)ではブランチへの push とプルリクエストで `QA-full`，`library:check`，`library:e2e` を実行します。[GUI の E2E 試験](development-ja.md#実際のウィンドウで一連の操作を検査する)では，Linux の仮想画面で文献の登録と検索，列幅の変更と並べ替え，フォント設定，保存ビューと引用リストの再開，CSL JSON の書き出しを確認します。バックアップからの復元後は，元の書誌ファイルへの自動更新が復元先に引き継がれないことも検査します。

`main` への push と手動実行（Run workflow）では両 OS の配布物も作成し，Actions に 14 日間保存します。手動実行ではリリースを公開しません。

1. 開発ブランチで [dist-workspace.toml](../dist-workspace.toml) の `[package].version` と [Writer 拡張のバージョン](../office/manifest/description.xml)を同じ値に更新し，`mise run dist:plan` を実行します。配布バージョンは診断用クレートのバージョンと独立しています。
2. `main` にマージし，Build の成功と配布物を確認します。
3. 確認したコミットにバージョンと一致する `v` 始まりのタグを付けて push します。次の例では `0.1.0` を公開します。

```sh
git fetch origin main
git tag -a v0.1.0 origin/main -m "Release v0.1.0"
git push origin refs/tags/v0.1.0
```

タグを push すると再ビルドと検査が始まります。公開直前にタグの参照先が検査済みのコミットと一致し，かつ `main` の履歴に含まれることを確認してから，公開ジョブが GitHub Releases に両アーカイブ，Writer 拡張とそれぞれの SHA-256 を登録します。`v0.1.0-rc.1` のようなタグの公開先はプレリリースです。書き込み権限は公開ジョブだけに付与します。既存リリースの上書きやタグの自動作成は行いません。
