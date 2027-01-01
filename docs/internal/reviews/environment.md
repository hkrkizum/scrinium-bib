# 開発環境の検証記録

2026-12-20 に x86_64 の Ubuntu（WSL2、Linux 6.6.87.2）で実施しました。Rust 1.100.0、SQLite 3.54.0、Mesa 26.3.1、GPUI 0.3.0 を使用しています。再現手順は [開発者マニュアル](../../development-ja.md) にあります。

| 要件・試験範囲 | 操作と期待値 | 観測結果 | 判定 |
| --- | --- | --- | --- |
| §6.1、§9.2 開発環境 | `mise run QA-ci` と `mise run build` が画面や Office なしで完了する | `reference-domain` の整形、Clippy、依存検査、ビルドに成功。単体・ドキュメントテストは各 0 件 | 合格 |
| §6.1 ドメインの独立性 | 画面接続を外し、空の Cargo キャッシュと `CARGO_NET_OFFLINE=true` で `mise run check` を実行する | GPUI の取得もビルドもせず完了 | 合格 |
| §6.1 SQLite の前提 | `mise run setup` で合成データ 2 件から「文献管」を検索し、1 件だけ取得する | FTS5 の trigram が「日本語の文献管理」に一致。メモリ上で完結 | 合格 |
| P0-A 補助検証、WSLg | `gpu:wayland` と `gpu:x11` で Vulkan のウィンドウを開き、各 10 フレームを描画する | 両方で Intel Arc 130T を選択し、正常終了 | 合格 |
| P0-A 補助検証、WSLg | `gpu:gpui` を両方式で実行し、フレームのコールバックで使用デバイスを確認する | 両方で `D3D12 (Intel(R) Arc(TM) 130T GPU (8GB))`、`software = false` を出力。GPUI が BIZ UDPGothic を認識 | 合格 |
| P0-A 補助検証、画面なし | `DISPLAY` と `WAYLAND_DISPLAY` を両方外して診断を起動する | 接続先の確認を促すエラーを表示し、終了コード 1 で終了 | 合格 |
| P0-A Windows 実機 | GPUI Kit、日本語 IME、10 万件の仮想一覧を Windows で評価する | 未計測。日本語の字形の目視確認と変換操作も残っている | 未実施 |
| P0-B，AT-05・06 | Windows で Word の操作を検証する | 開発環境の構築段階。文書は未使用 | 未実施 |
| AT-07（任意） | EndNote で引用を変換する | 互換性の参考情報。リリース条件から除外 | 未実施 |

WSLg の X11 では EGL が DRI3 の警告を出しました。Vulkan の Dozen も試験用ドライバーである旨を出力します。GPUI のデバイス名から利用した描画 API までは特定していません。今回の確認は描画経路の起動までです。

## GPUI の依存関係

診断用の Cargo.lock（現在は[共通の Cargo.lock](../../../Cargo.lock)に統合） には RustSec が保守終了を通知した間接依存が 4 件あります。
[ttf-parser](https://rustsec.org/advisories/RUSTSEC-2026-0192.html)、[zvariant](https://rustsec.org/advisories/RUSTSEC-2026-0370.html)、[zbus_names](https://rustsec.org/advisories/RUSTSEC-2026-0371.html)、[zvariant_derive](https://rustsec.org/advisories/RUSTSEC-2026-0372.html) です。

標準の監査設定ではこの 4 件で失敗します。開発専用の `gpu:check` に限り、保守終了の通知を警告として表示します。本体の依存には含めていません。GPUI Kit との組み合わせを選ぶときに再監査し、本体への採用可否を判断します。
