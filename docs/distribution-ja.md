# 配布版の入手とリリース

[Windows](#windows) · [Linux](#linux) · [旧版からの更新](#旧版からの更新) · [開発者向けの検証](#開発環境で検証する) · [リリース手順](#リリースを公開する)

## アプリを起動する

[GitHub Releases](https://github.com/hkrkizum/scrinium-bib/releases/latest) の Assets から，利用する OS の配布ファイルと，ファイル名の末尾に `.sha256` が付いた検証用ファイルを取得します。両方を同じフォルダーに保存してください。更新する場合は，先に[旧版からの更新](#旧版からの更新)を確認してください。

| 対象 | 配布ファイル | 起動方法 |
| --- | --- | --- |
| [Windows 11 x64・インストーラ](#windows) | `scrinium-bib-x86_64-pc-windows-gnu-setup.exe` | スタートメニューの「Scrinium Bib」 |
| [Windows 11 x64・単体版](#windows) | `scrinium-bib-x86_64-pc-windows-gnu.zip` | `scrinium-bib.exe` |
| [Ubuntu 22.04・24.04 x64](#linux) | `scrinium-bib-x86_64-unknown-linux-gnu.tar.gz` | `scrinium-bib` |

**v0.11.2 以前の Windows 版は ZIP のみです。** 初回起動で「ライブラリを選択」が開いたら，[はじめての Scrinium Bib](getting-started-ja.md#ライブラリを作る) に進みます。

[v0.9.0](https://github.com/hkrkizum/scrinium-bib/releases/tag/v0.9.0) で Linux 版 Writer を使う場合は，[当時の拡張機能の手順](https://github.com/hkrkizum/scrinium-bib/blob/v0.9.0/docs/writer-ja.md)を参照してください。v0.10.0 以降は [Word の DOCX](writing-ja.md#保存した-docx-と-odt-を整形する) と [Writer の ODT](writer-ja.md) を本体で読み込みます。

ZIP または tar.gz を展開した場合は実行ファイル 1 個を移して使えます。PDF ビューア，原稿プレビュー，標準の引用スタイルと言語データを内蔵しています。ライブラリや添付 PDF の保存場所は[設定](settings-ja.md)で変更できます。

### Windows

アプリ本体はどちらも同じです。実行ファイルとインストーラにはコード署名を付けていません。選んだファイルと対応する `.sha256` の保存先で PowerShell を開き，次のいずれかを実行します。

#### スタートメニューから起動したい場合

```powershell
$setup = "scrinium-bib-x86_64-pc-windows-gnu-setup.exe"
$expected = ((Get-Content "$setup.sha256" -Raw -ErrorAction Stop) -split "\s+")[0]
if ((Get-FileHash $setup -Algorithm SHA256 -ErrorAction Stop).Hash -ne $expected) {
    throw "Checksum mismatch"
}
Start-Process -FilePath ".\$setup" -Wait
```

1. インストーラで [MIT ライセンス](../LICENSE)を読み，同意する場合はチェックを入れて次へ進みます。
2. インストール先を選びます。既定は現在のユーザーの `%LOCALAPPDATA%\Programs\Scrinium Bib` です。管理者権限を使わず書き込める場所を選んでください。文献の保存先は[ライブラリの設定](settings-ja.md#保存場所を変更する)で変更します。
3. スタートメニューの「Scrinium Bib」から起動します。更新時はアプリを閉じて新版のインストーラを実行します。登録済みの場所を使います。別の場所に移す場合は，設定を残してアンインストールし，再度インストールしてください。

**削除するとき**は Windows の「設定」→「アプリ」→「インストールされているアプリ」で Scrinium Bib を選びます。端末設定は通常残ります。削除を選択すると，既定の設定フォルダーのアプリ設定，ショートカット，最近開いたライブラリの履歴を削除します。同じユーザーの ZIP 版にも影響します。ライブラリ，添付 PDF，原稿，バックアップ，追加したスタイルは残ります。

v0.11.3 のインストーラでは，場所は既定値に固定され，削除時の設定も常に残ります。

#### 好きなフォルダーで使いたい場合

ZIP を展開して，実行ファイル 1 個で使えます。スタートメニューへの登録はありません。

```powershell
$zip = "scrinium-bib-x86_64-pc-windows-gnu.zip"
$expected = ((Get-Content "$zip.sha256" -Raw -ErrorAction Stop) -split "\s+")[0]
if ((Get-FileHash $zip -Algorithm SHA256 -ErrorAction Stop).Hash -ne $expected) {
    throw "Checksum mismatch"
}
Expand-Archive $zip -DestinationPath .\scrinium-bib -ErrorAction Stop
.\scrinium-bib\scrinium-bib.exe
```

### Linux

Ubuntu 22.04・24.04（x64）では，次の手順で展開して起動します。v0.10.2 からキーボード処理のライブラリを本体に組み込みました。`libxkbcommon-x11-0` を個別に入れる必要はありません。

```sh
sha256sum --check scrinium-bib-x86_64-unknown-linux-gnu.tar.gz.sha256 &&
  tar -xzf scrinium-bib-x86_64-unknown-linux-gnu.tar.gz &&
  ./scrinium-bib-x86_64-unknown-linux-gnu/scrinium-bib
```

### Ubuntu・WSL2 で起動できないとき

- **旧版で `libxkbcommon-x11.so.0` が見つからない**　v0.10.2 以降の実行ファイルに入れ替えます。複数のコピーがあるときは展開先で `./scrinium-bib` を実行します。
- **共有ライブラリの不足**　`ldd ./scrinium-bib` で `not found` の行を確認します。v0.12.0 は glibc 2.35 以降，GCC のランタイムと `libxcb.so.1` を使用します。Ubuntu 20.04 など古い環境では OS を更新してください。
- **ウィンドウを表示できない**　X11 または Wayland，グラフィックスドライバー，フォントを確認します。WSL2 では Windows 側で [WSLg の動作条件](https://learn.microsoft.com/ja-jp/windows/wsl/tutorials/gui-apps)を確認します。ドライバーも Windows 側で更新します。

最小構成の Ubuntu で描画環境や日本語フォントが不足している場合の例です。GPU を使用するときは機器に対応したドライバーを選びます。

```sh
sudo apt-get update
sudo apt-get install libxcb1 libgcc-s1 libfontconfig1 libwayland-client0 libvulkan1 libegl1 mesa-vulkan-drivers fonts-noto-cjk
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

### OSS ライセンスを確認する

[「ライブラリ」→「OSSライセンス」](library-guide-ja.md#oss-ライセンスを確認する)で本体と第三者のソフトウェアやデータの権利表示を検索できます。`option-ext` には MPL 2.0 に基づくソースと[配布元](https://crates.io/api/v1/crates/option-ext/0.2.0/download)を収録しています。実行ファイルに `--licenses-json` を付けて起動すると，一覧を JSON 形式で標準出力に書き出します。

## 旧版からの更新

1. アプリ上部の「バックアップ」で[完全バックアップ](settings-ja.md#自動保存と完全バックアップ)を作ります。**端末の設定，執筆先の登録情報，作業中の原稿，書誌ファイルは別に保管してください。** 追加した CSL も[端末の設定フォルダー](settings-ja.md#端末の設定とライブラリの設定)にあります。
2. アプリを終了してから，[Windows](#windows) または [Linux](#linux) の手順で新版をインストールするか，別の場所に展開します。旧版の実行ファイルを残す場合は，どちらの版を起動しているか確認してください。
3. 下の表で執筆先の引き継ぎ方法を確認してから，新版を起動します。以前のライブラリが開かない場合は「既存のライブラリ」で元の SQLite ファイルを指定してください。文献，添付 PDF，執筆先を確認します。

| 更新前の状態 | 執筆先の引き継ぎ |
| --- | --- |
| v0.10.3〜v0.11.5 で登録済み | 同じ端末とライブラリで登録内容を確認し，旧原稿のキーと新しい引用 ID の対応を点検してください。 |
| v0.10.2 以前で登録済み | v0.10.3 でプロジェクトの保存形式が変わり，以前の登録情報は読み込めません。環境変数 `SCRINIUM_CONFIG_DIR` に新しい空のフォルダーの絶対パスを指定して起動します。元のライブラリを開き，[執筆先を登録し直します](settings-ja.md#原稿と執筆先を移す)。 |
| 執筆先の登録なし | 設定フォルダーを変える必要はありません。 |

### 固定の引用 ID を初めて使うとき

1. 以前のライブラリを開くと，アプリは DB の隣に移行前のコピーを作り，登録済みの文献にそれぞれ[引用 ID](writing-ja.md#引用-id-とラベルを使い分ける)を発行します。以前の登録元キーも残ります。移行前の DB の複製を別々に開くと，それぞれに異なる ID が発行されます。別の端末に移すときは，移行後に作成したバックアップを使ってください。
2. 元の原稿は自動で書き換わりません。旧原稿のキーと新しい ID は異なるため，[引用の点検・一括修復](writing-ja.md#引用をまとめて点検して修復する)で対応する文献を確認してください。訂正を自動反映する書誌で確認が求められたら，更新前に原稿と出力先の組み合わせを調べてください。
3. DOCX・ODT の本文で `[@Aoki2024]` のように引用していた場合は，[仮引用の記法](writing-ja.md#仮引用の記法を選ぶ)で「Pandoc 互換」を選びます。Quarto では既存書誌を保護したまま使う方法と，原稿の複製で引用と書誌を一緒に切り替える方法があります。

### v0.11.5 で確認すること

v0.11.4 のライブラリをそのまま開けます。初回は識別子の照合に使う検索索引を再作成するため，大きなライブラリでは通常より時間がかかります。元の文献や添付 PDF の一括変更は行いません。

- 旧版で取り込んだ EndNote の受入番号から PMID を補うには，「ライブラリ」→「重複の確認」→「EndNote の PMID を確認」を開きます。
- 再取込時に資料の識別子が異なるときは，[確認待ちの PDF](library-guide-ja.md#再取込で-pdf-が確認待ちになったとき)を確認します。
- Quarto ではハイフンに隣接した引用と複数行の頁指定の検出が変わります。以前の投稿記録は残ります。原稿をもう一度点検して，必要に応じて新しい記録を作成してください。

### v0.11.4 で確認すること

v0.11.3 のライブラリはそのまま使えます。文献の再取込は不要です。

- 取込と提出前の確認では，全角と半角の数字で書かれた同じ PMID を重複として扱います。先頭のゼロは区別し，登録済みの表記は保ちます。
- DOI と DOI リンクの指す文献が異なる場合，Word と CSL JSON の両方で不一致を確認できます。既存の原稿は自動で書き換えません。
- 設定で日本語と英語を切り替えられます。[コマンドパレット](library-guide-ja.md#コマンドパレットで操作を探す)では，どちらの言語でも操作を検索できます。
- Windows の新規インストールでは MIT ライセンスの確認後に保存先を選べます。更新時は登録済みの場所を使います。[設定を削除する場合の注意](#windows)もご確認ください。

### v0.11.3 で Windows インストーラに切り替える場合

ZIP 版を終了してから，[インストーラ](#windows)を実行します。スタートメニューで「Scrinium Bib」を選び，これまでのライブラリが開くことを確認してください。v0.11.2 とデータ形式は同じで，文献の再取込は不要です。

以前の ZIP 版の実行ファイルとショートカットは残ります。同じ名前の実行ファイルがインストール先にある場合は，そのファイルを別の場所に移してからインストーラを再実行してください。ZIP 版を引き続き使うこともできます。

### v0.11.2 で確認すること

- v0.11.1 までの投稿記録は引き続き比較できます。新しい記録には出力時の照合情報が加わるため，旧版で開けない場合があります。以前の記録を残し，複数の端末で比較するときはアプリの版をそろえてください。
- ライブラリや添付 PDF を入れ替えた場合は，[取込履歴](library-guide-ja.md#同じ入力を取り込み直す)で処理済みの文献を確認し，再度プレビューしてください。旧版の履歴から添付を再確認する際に，元の PDF が必要になる場合があります。
- 既存の引用キーや原稿は自動変換されません。書誌に使えないキーがある場合は，[引用の点検・修復](writing-ja.md#引用をまとめて点検して修復する)で文献との対応を確認してください。

### v0.11.1 で確認すること

- 管理 PDF を外部で編集した場合は，解除の前に添付を点検してください。登録後に内容が変わったファイルや，判定できない旧版の削除待ちファイルは保留されます。
- [投稿前チェック](writing-ja.md#投稿時の記録を残して改訂後や別の端末で比較する)で作成する記録は第 2 版です。旧版の JSON とも比較できます。記録がない情報は比較できません。v0.11.0 では第 2 版を開けないので，従来の記録を残してください。
- 新しい引用指定を使うときは，別の端末も更新してください。従来の仮引用は引き続き使用できます。取込履歴や削除待ち情報を記録するため，更新前にライブラリと原稿を保存してください。バックアップに原稿は含まれません。

### v0.11.0 で確認すること

- **バックアップの履歴**　別のライブラリのバックアップが世代整理で消えるのを防ぐため，履歴を新しく作ります。以前の保存先は残ります。古い世代を使うには「バックアップ」→「別の場所に復元」で保存フォルダーを指定します。更新後に[完全バックアップ](settings-ja.md#手動で完全保存する)を作り，検証してください。
- **原稿と書誌**　旧版でも作業する場合は，整形前の原稿と旧版の書誌を保管してください。新版で書き出した DOCX には，旧版が解釈できない追加の書誌項目があります。
- **投稿時の記録**　[比較用の JSON](writing-ja.md#投稿時の記録を残して改訂後や別の端末で比較する) を保存できます。移行先ではライブラリと執筆先を設定し，対応する文献を確認します。書き込み許可は移りません。

### v0.10.5 で確認すること

- **Word・Writer**　[仮引用の記法](writing-ja.md#仮引用の記法を選ぶ)を変更するとき，引用が消えたり別の文献になったりする段落を確認できます。先に原稿を保存してください。
- **BibTeX**　記事番号は号の `number` から `eid` に変わります。以前に書き出したファイルは，号と記事番号を確認してから再出力してください。出力先のソフトによっては `eid` が表示されません。
- **NBIB**　登録済みの追加項目も `STAT:MEDLINE` などで検索できます。再取込は不要です。

### v0.10.4 で変わる操作

ライブラリ画面で **Ctrl+Shift+P** を押すと，コマンドパレットが開きます。新規プロジェクトの作成は **Ctrl+Shift+N** に変わりました。[ショートカットキー一覧](library-guide-ja.md#ショートカットキーを確認する)は Ctrl+K に続けて Ctrl+S を押すと開きます。ここでは初期設定のキーを示します。

### v0.10.4 以降から旧版に戻す場合

**更新前のライブラリ，設定，原稿を一緒に保管してください。** 旧版に戻す場合は，保管しておいたコピーを使います。

- **DOCX**　v0.10.4 以降で仮引用から作成した「Word 標準 DOCX」と「CSL 整形版」には，[再整形に使う記法](writing-ja.md#整形済みの原稿を開く)を保存します。DOI と出版社の URL が両方ある文献では，それぞれを別の項目として記録します。v0.10.3 以前の Scrinium Bib は，新しい管理情報と，この 2 項目を保持する書誌形式（v2）を読み込めません。整形結果を渡すには，引用フィールドと Scrinium の管理情報を取り除いた「投稿用 DOCX」を使います。編集を続けるには仮引用が残る元の原稿を使います。
- **欠落した PDF**　[部分復元](settings-ja.md#一部の-pdf-を回収できないとき)で PDF 本体を回収できなくても，保存時の SHA-256 があれば v0.10.4 以降はその値を保持します。旧版ではこの記録を無視することがあります。別の PDF を誤って関連付けないように，ファイルの内容を確認してください。

### Writer 拡張機能を使っていた場合

v0.10.0 以降は専用の拡張機能を配布しません。**旧拡張で挿入した引用は自動変換されません。** 既存の原稿を引き続き旧方式で編集する場合は，原稿と対応する旧版を保管してください。旧方式の引用を含むファイルは新しい執筆先に登録できません。

1. 旧拡張が不要になったら，LibreOffice の拡張機能マネージャーで「Scrinium Bib for Writer」を削除し，LibreOffice を再起動します。
2. 新しい執筆先には，仮引用を使う編集用の ODT を用意します。「執筆先」→「原稿ファイルから開始…」で登録します。
3. 文献を選んで Ctrl+Shift+C でコピーし，Writer に貼り付けて保存します。「原稿プレビュー…」で整形結果を確認し，別名の ODT または PDF に[書き出します](writer-ja.md#別名で書き出す)。

### 旧試験版の Word アドインを解除する

**過去に試験版のアドインを登録した方だけ**，当時のファイルを移動・削除する前に次の操作を行ってください。本体を更新してもアドインの登録は残ります。通常配布版だけを使っていた方は操作不要です。

1. Word の「ファイル」→「オプション」→「アドイン」で「COM アドイン」を開き，「Scrinium Word Probe」のチェックを外します。作業中の文書を保存し，Word を終了します。
2. 登録に使った試験版の Scrinium Bib で「設定」→「PDF と引用」→「Microsoft Word 連携」→「登録を解除」を選びます。手動で DLL を登録した場合は，当時のフォルダーで同じユーザーとして `.\word-registration.exe unregister` を実行します。
3. 解除を確認してから，試験版のファイルを片付けます。DLL の位置や登録内容が一致しない場合は無理に削除せず，登録した版と場所を確認してください。

旧試験版で作成した原稿は[整形済みの原稿を開く](writing-ja.md#整形済みの原稿を開く)から確認できます。新しい原稿では「執筆先」から Word 原稿を登録してください。

### 以前の「原稿」や日本語の引用キーを使っていた場合

- 以前の「原稿」は[引用リスト](writing-ja.md#引用リストを保存する)から開いて編集できます。原稿ファイルとの連携は「執筆先」から設定します。
- [Quarto の執筆先](writing-ja.md#quarto-の執筆先を設定する)に既存の書誌を指定するには「既存の書誌から開始…」を選びます。文献一覧で Ctrl+Shift+C を押すと書誌に文献を追加して引用をコピーします。Ctrl+C では書誌を更新しません。
- 日本語の登録元キーを含む文献にも，ほかの文献と同じ規則で引用 ID を発行します。原稿で日本語の著者名や年を見たい場合は，[ラベル付き引用を設定](writing-ja.md#日本語文献を-quarto-2-で使う)してください。

### v0.5.2 からの更新

v0.5.3 から PDF ビューアを本体に組み込みました。新版だけを使う場合は旧版の `pdfium/` フォルダーや計測用の `reference-cli` をコピーする必要はありません。フォントを埋め込んでいない日本語の PDF には OS の日本語フォントを使います。

**v0.5.2 以前の配布版**に戻す可能性がある場合は，旧版をフォルダーごと保管してください。旧版で PDF を表示するには，同梱の `pdfium/` フォルダーが必要です。旧版を再配布する場合は同梱のライセンス文書をすべて残してください。

v0.5.1 以前に戻す際は，[配色とサイドバー](settings-ja.md#画面の配色を変更する)，[保存ビューや引用リストの設定](writing-ja.md#保存場所と旧版に戻す手順)も確認してください。

## 開発環境で検証する

[開発環境](development-ja.md#linuxwsl2-で開発を始める)のある Linux または WSL2 で実行します。Linux 版は Ubuntu 22.04 のヘッダーとライブラリを一時フォルダーに展開してリンクします。初回は [固定した Ubuntu パッケージ](../scripts/ubuntu-22.04.sha256)と libxkbcommon のソースを取得し，SHA-256 を照合します。取得ファイルは `target/linux-downloads/` に保存し，再利用時にも検証します。ホストのシステムライブラリは置き換えません。

```sh
sudo apt-get install build-essential pkg-config curl xz-utils libxcb1
mise run dist:plan
mise run dist:windows
mise run dist:linux
```

- `dist:plan` は [cargo-dist の設定](../dist-workspace.toml)と[配布計画](../scripts/test-dist.nu)を照合します。タグ，両アーカイブの名前と内容，チェックサムの名前，権利表示，Windows の DLL の許可リストを確認します。両 OS の実行ファイルはビルドしません。
- `dist:windows` と `dist:linux` は Nix の `cross` シェルで [dist.nu](../scripts/dist.nu) から [build.nu](../scripts/build.nu) を呼び，デスクトップ版をビルドします。作業用の `target/dist-stage/` を共有するため，同じ作業ツリーでは順番に実行してください。
- 出力先は `target/distrib/` です。アーカイブの SHA-256 と，展開したファイルがステージングした実行ファイル 1 個と一致することを確認します。Windows 版のインストーラは，照合済みの EXE を [NSIS の定義](../scripts/windows-installer.nsi)で包みます。Linux 版はシステムのローダーと共有ライブラリで動作することも検査します。

### 実行ファイル単体で検査する

Linux ではパッケージ作成時に，Windows では Actions の Windows ランナーで[配布物の検査](../tests/test_distribution.py)を実行します。検査に Word や LibreOffice は不要です。

- PDF の全体表示，拡大表示，文字抽出，選択範囲，改行をまたぐ検索を検査します。
- DOCX と ODT からページと PDF を生成し，リリース版に開発用の文書検査コマンドや旧アドインの機能が残っていないことを確認します。
- 本体と CSL の権利表示を原文と照合し，Hayro，フォント，Adobe CMap，ICC プロファイルなどの表示を確認します。
- `--check-citation-styles` で一時フォルダーに 6 系統の本文引用と参考文献を生成します。Windows ランナーでは `SCRINIUM_TEST_STYLE_CLIPBOARD=1` を設定し，日本語の標準テキストと斜体・上付きの HTML を同時にクリップボードへ書き込み，両形式を読み戻します。

展開済みの配布候補を再検査するには，配布候補と同じコミットのリポジトリで，実行ファイルが 1 個だけ入ったフォルダーを指定します。たとえば，リポジトリ直下の `package` に実行ファイルを置いた場合は次のコマンドです。各 OS でその OS 用の実行ファイルを使ってください。

| 環境 | リポジトリのルートで実行するコマンド |
| --- | --- |
| Linux | `python3 -B tests/test_distribution.py package` |
| Windows | `python -B tests/test_distribution.py package` |

`--attribution-only` は CSL の権利表示だけを確認するオプションです。配布候補の検査では付けずに実行し，DOCX・ODT と PDF の検査まで完了したことを確認します。

## リリースを公開する

[Build ワークフロー](../.github/workflows/build.yml)の全検査では，Ubuntu 24.04 で `QA-full`（依存方向の検査を含む），`compare:check`，`library:check`，[画面の E2E](development-ja.md#実際のウィンドウで一連の操作を検査する)を順に実行します。並行して Windows・Linux 版をビルドします。Linux 版は実際の配布ファイルを Ubuntu 22.04・24.04 のコンテナに渡し，どちらも `libxkbcommon-x11.so.0` がない状態で，初回画面を表示して Esc で終了するまでを[検査](../tests/test_linux_startup.py)します。Windows 版は `windows-2025` で検査します。[インストール試験](../tests/test_windows_installer.py)では ZIP とのバイト単位の一致，起動，スタートメニューと削除用の登録，再インストール，削除後の利用者データの保持を確認します。

| 実行のきっかけ | コードと画面の検査 | 配布物の作成と検査 | GitHub Releases で公開 |
| --- | --- | --- | --- |
| 開発ブランチへの push | PR を作成・更新したときに実施 | 同左 | なし |
| プルリクエスト，`main` への push | [変更範囲に応じて選択](development-ja.md#github-actions-の検査範囲) | 全検査のときに両 OS | なし |
| 手動実行（既定） | 実施 | 両 OS | なし |
| `v` で始まるタグの push | 再利用できない場合に実施 | 検証済みの配布物を再利用するか，再ビルドして検査 | 配布物とタグの照合に合格した場合のみ |

**タグを付けずに配布候補を試す場合**は，[Actions の Build](https://github.com/hkrkizum/scrinium-bib/actions/workflows/build.yml) で「Run workflow」から対象ブランチを選び，直前のコミットだけを調べる選択肢はオフのまま実行します。成果物は `scrinium-bib-windows-x64` と `scrinium-bib-linux-x64` で，保存期間は 14 日間です。ダウンロードした外側の ZIP を展開すると，OS ごとの配布ファイルとそれぞれの `.sha256` が入っています。Windows 用には単体版 ZIP とインストーラの両方を収録しています。

### 検証済みのコミットにタグを付ける

版番号の基準はルートの [Cargo.toml](../Cargo.toml) にある `[workspace.package].version` です。本体の各クレートはこの値を継承します。デスクトップ版，PDF レンダラー，[cargo-dist](../dist-workspace.toml) の版番号と各 `Cargo.lock` のローカルパッケージは [更新タスク](../scripts/release_version.py) で同期します。比較ツール自身は `0.0.0` のままです。外部依存は更新しません。

版番号には `0.12.0` や `0.12.0-rc.1` のような形式を使います。Windows のバージョン情報に合わせて各数値は 0 から 65535，投稿記録に合わせて全体で 128 文字以内とします。ビルドメタデータ（`+build` など）は使えません。

GitHub Actions は検証済みの成果物を再利用する前にも版番号を照合します。不一致があれば，目的の版番号で更新タスクを再実行し，差分を確認してください。タスクはタグの作成や push を行いません。

1. 開発ブランチで `mise run version:bump 0.12.0` のように，先頭の `v` を除いた新しい版番号を指定します。`mise run version:check` と `mise run dist:plan` を実行し，変更されたマニフェストとロックファイルをまとめてコミットしてください。
2. [プルリクエスト](development-ja.md#プルリクエストを作成する)を通して `main` にマージします。対象の `main` で配布ジョブが省略された場合は，手動で全検査を実行してください。両 OS の配布物を確認できたコミットの SHA を控えます。
3. Nushell で次を実行し，検証したコミットの SHA を入力します。タグ名はそのコミットの配布バージョンから取得します。実行前に，その版が未公開であることを確認してください。

```nu
do {
    git fetch origin main
    let sha = input "Verified commit SHA: " | str trim
    if $sha !~ '^([0-9a-f]{40}|[0-9a-f]{64})$' {
        error make {msg: "Expected the full commit SHA from GitHub"}
    }
    git merge-base --is-ancestor $sha origin/main
    let version = git show $"($sha):Cargo.toml" | from toml | get workspace.package.version
    let tag = $"v($version)"
    git tag -a $tag -m $"Release ($tag)" $sha
    git push --no-follow-tags origin $"refs/tags/($tag)"
}
```

タグの push 後に，タグ名と配布バージョンが一致し，対象コミットが `main` の履歴にあることを確認します。次に，同じリポジトリの `main` への push で実行した Build のうち，コミットの SHA が完全に一致するものを探します。

- 全検査と両 OS の起動試験に合格した実行があれば，その実行の ID と成果物の ID を指定して配布物を取得します。PR や手動実行の成果物は使いません。
- 該当する実行がない場合や，検査の省略，成果物の欠落や期限切れがある場合は，タグのコミットから再ビルドして全検査を行います。
- 成果物の出所やハッシュが一致しない場合は，公開を中止します。

公開ジョブでは，GitHub に記録された成果物のハッシュと，両アーカイブと Windows インストーラのファイル名および SHA-256 を照合します。公開直前に，タグの参照先が変わっていないことと `main` の履歴に含まれることを再確認します。どちらの経路も[手動での試験](development-ja.md#github-actions-の検査範囲)が可能です。

公開ジョブだけが書き込み権限を持ち，GitHub Releases に両アーカイブ，Windows インストーラ，それぞれに対応する `.sha256` の計 6 ファイルを登録します。`v0.11.0-rc.1` のように版名にハイフンがある場合はプレリリースになります。タグの自動作成や既存リリースの上書きは行いません。
