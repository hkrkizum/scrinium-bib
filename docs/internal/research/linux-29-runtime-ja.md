# v0.10.2 の Linux 配布と起動試験

## 起動できなかった理由

WSL2 で v0.10.1 の展開後に `libxkbcommon-x11.so.0` が見つからず，起動前に停止した。Ubuntu 24.04 の最小構成でも，配布ファイルの `ldd` に同じ不足が出た。アーカイブ内の実行ファイルは 1 個だが，キーボード処理に必要な共有ライブラリは OS 側に依存していた。

さらに `readelf -VW` で調べると，v0.10.1 には `GLIBC_2.39` への参照があった。Ubuntu 22.04 に入っている glibc 2.35 で起動できるように，最終リンク時に使うヘッダーとライブラリも固定する。

## 技術検証

| 構成 | 実測結果と判断 |
| --- | --- |
| musl の完全静的リンク | 最小プログラムで `dlopen` が `Dynamic loading not supported` を返した。GNU 版は読み込めた。GPUI が実行時に Vulkan や EGL の実装を選ぶため，GNU の動的ローダーを残す。 |
| XKB と XCB 本体を静的リンク | 直接依存を 4 件に減らせたが，Ubuntu 22.04 と 24.04 の両方で初回画面の表示前に SIGSEGV が発生した。Mesa のソフトウェア Vulkan ドライバーが画面の対応状況を照会する処理で停止した。 |
| XKB と XCB の XKB 拡張を静的リンクし，XCB 本体を共有 | 両環境で初回画面を表示し，Esc で正常終了した。アプリと描画ドライバーが同じ実装で XCB 接続を扱えるこの構成を採用した。 |

## 配布版の作り方と境界

[配布手順](../../distribution-ja.md#開発環境で検証する)の `mise run dist:linux` でビルドする。

1. [ビルドスクリプト](../../../scripts/build/linux-runtime.nu)が [Ubuntu 22.04 のパッケージ一覧](../../../scripts/build/ubuntu-22.04.sha256)を読み，Ubuntu のスナップショット（2025-01-01 UTC）から取得する。libxkbcommon 1.7.0 は公式のソースを取得する。初回とキャッシュ再利用時に SHA-256 を照合する。
2. パッケージを一時ディレクトリに展開し，Meson と Ninja でクライアント用のライブラリをビルドする。`libxkbcommon.a`，`libxkbcommon-x11.a`，`libxcb-xkb.a` を組み込む。libxkbcommon，libxcb，xcb-proto の表示義務に対応するため，ライセンスをアプリに収録する。
3. [最終リンク後の検査](../../../scripts/build/build.nu)で動的ローダーと glibc のバージョン，直接依存とその解決先を確認する。許可する直接依存は `libxcb.so.1`，`libgcc_s.so.1`，`libm.so.6`，`libc.so.6`，`ld-linux-x86-64.so.2`。ビルド環境を指す探索パスや glibc 2.35 を超える参照は拒否する。

XCB が使う Xau と Xdmcp などの間接依存，画面表示用の X11 または Wayland，描画ドライバーとフォントは OS が提供する。WSL2 の WSLg と実機 GPU は今回のコンテナ試験の対象外とした。

## 回帰試験

[Build](../../../.github/workflows/build.yml) ではプルリクエスト，main，リリースタグで実際の Linux アーカイブを検証する。Ubuntu 22.04 と 24.04 のコンテナをビルド環境から分離し，Xvfb と Mesa のソフトウェア描画を使う。

- チェックサム照合後に展開し，[起動試験](../../../crates/scrinium-e2e/src/distribution/linux.rs)で `libxkbcommon-x11.so.0` が環境に存在しないこと，起動時の依存に XKB や未解決の項目がないことを確認する。
- 新しいホームディレクトリで引数なしで起動し，対象プロセスの「ライブラリを選択」が実際に表示されるまで待つ。Esc を送って終了コード 0 を確認する。タイムアウトや異常終了は失敗とする。両環境の成功を公開条件に含める。

配布前の監査で [RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740.html) と [RUSTSEC-2026-0741](https://rustsec.org/advisories/RUSTSEC-2026-0741.html) を検出した。zbus 5.19.2・6.11.0 と zvariant 5.15.2 に更新し，上流が修正した zbus 5 系の暫定パッチとその検査例外を削除した。
