# Windows 単体版とインストーラの配布

## 選択した構成

Windows 11 x64 の利用者が，展開した実行ファイルを任意の場所に置く方法と，現在のユーザーのスタートメニューに登録する方法を選べるようにする。両方とも同じアプリを使い，管理するライブラリや添付 PDF の形式も同じままにする。

[配布タスク](../../../scripts/release/dist.nu)で Rust 製の cargo-dist が ZIP を作る。ZIP の内容がビルド済みの EXE 1 個とバイト単位で一致することを確認してから，同じ EXE を [NSIS](../../../scripts/release/windows-installer.nsi) に渡す。Nix の cross シェルに NSIS 3.12 を追加した。Linux 上で両形式を組み立てられ，インストーラ専用のアプリ再ビルドや手元の Windows SDK は不要になる。

## Rust の候補

| ツールまたはクレート | 今回の判断 |
| --- | --- |
| [cargo-dist 0.34.0](https://crates.io/crates/cargo-dist/0.34.0) | 現在の汎用ビルドと単体版の検査を継続する。 |
| [cargo-wix 0.3.9](https://docs.rs/crate/cargo-wix/0.3.9/source/src/create.rs) | ビルド済みの EXE から MSI を作れる。公開版では WiX 3 の candle.exe と light.exe が必要になる。組織での MSI 配布が要件になった時点で現行 WiX への対応を再確認する。 |
| [cargo-packager 0.11.8](https://docs.rs/crate/cargo-packager/0.11.8/source/src/package/nsis/mod.rs) | NSIS にも対応する。今回必要な機能は Nix の makensis で実現でき，パッケージ設定を増やさずに済む。 |
| [msi 0.11.1](https://docs.rs/msi/0.11.1/msi/) | MSI のテーブルやストリームを操作できる。インストール手順，更新，削除，復旧を設計する範囲が広いため，既存パッケージの検査が必要になったときの候補とする。 |

## 導入と検査

- [NSIS の利用条件](https://nsis.sourceforge.io/License)と，配布アプリのライセンスを区別する。標準のインストーラ機能を使い，アプリの実行時依存や同梱ライブラリを追加しない。
- インストールはユーザー単位とし，スタートメニューと Windows のアンインストール情報を登録する。削除対象はアプリ本体，アンインストーラ，ショートカットと登録情報に限定する。フォルダーの再帰削除は行わない。
- [Windows の検査](../../../crates/scrinium-e2e/src/distribution/installer.rs)は未導入の GitHub ホストランナーでのみ動作する。インストール後に単体版と比較し，実際に引用処理を起動する。さらに，保存先に別ファイルを置き，再インストールと削除を経てもその内容が保たれることを確認する。
- ZIP，インストーラ，Linux 用 tar.gz にはそれぞれ独立した SHA-256 を付ける。コード署名と自動更新は今回の対象外。操作方法は[配布ガイド](../../distribution-ja.md#windows)を参照する。
