# Linux 版の D-Bus 依存関係

GPUI 0.3.0 で使う AccessKit と ashpd 0.13 が zbus 5 系を要求するため，[zbus 5.19.0](https://crates.io/crates/zbus/5.19.0) のライブラリ部分をここで管理する。6 系は crates.io の修正版 6.9.0 以降を使う。

- [配布元](https://static.crates.io/crates/zbus/zbus-5.19.0.crate)の SHA-256 は `5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`。収録したのは `src/`，[MIT ライセンス](zbus/LICENSE)，README，Cargo.toml。マニフェストは開発用ターゲットと開発用依存を除き，ワークスペースを分けて整形した。
- Rust の安全性検査では，このマニフェストと上流のままの一部ファイルを SHA-256 で固定する。修正するヘッダー処理にはアプリと同じソース検査を適用する。
- [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) への対応は [上流の修正](https://github.com/z-galaxy/zbus/pull/2251)を参照。5 系では拡張フィールドを読み飛ばし，フラグは既知のビットのみを取り出す。無効なコード 0 や既知の項目の型不一致は拒否する。`mise run library:check` で回帰試験を実行する。
- ローカル依存には crates.io の自動監査が及ばないため，更新時には [zbus の勧告](https://rustsec.org/packages/zbus.html)を確認する。上流で修正版を利用できるようになったら，Cargo のパッチ，この複製，ハッシュ一覧，5 系専用の試験とライセンス収録処理を一緒に外す。
