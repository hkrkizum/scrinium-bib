# 10 万件の文献一覧で連続する検索をまとめる効果

## 結果

表題の先頭から 8 通りの検索語を待ち時間なしで続けて送った。最初の送信直前から，最後の検索結果の全 ID がワーカーから返るまでを測定した。

| 処理 | 中央値 | p95 | 30 回で受信した検索結果 |
| --- | ---: | ---: | ---: |
| v0.10.5 の待ち行列 | 906.2 ms | 2,692.6 ms | 240 件 |
| 最新の検索を優先 | 4.8 ms | 19.8 ms | 30 件 |

違いの大半は，途中の広い検索を実行せずに済むことによる。途中の検索は最大 10 万件に一致し，最後の検索は 1,000 件に絞られる。単一の検索，文字入力から画面の描画までの時間，普段の入力速度での改善率は，この値から推定できない。

## 条件

- Linux の Nix デスクトップ開発環境。組み込み SQLite，開発用ビルド。共有環境で，別のビルドも動いていた。
- 一時ファイルシステム上に合成データだけを入れた SQLite を作成した。表題は `Study 00000` から `Study 99999`，年は 2000 年から 2019 年の繰り返し。索引を再構築した後のサイズは 36,282,368 バイト。
- 同じプロセスに [v0.10.5 のワーカー](https://github.com/hkrkizum/scrinium-bib/blob/v0.10.5/tools/gpui-probe/src/bin/library/worker.rs) と [変更後のワーカー](../../../crates/reference-runtime/src/services/worker.rs) を読み込んだ。両方に同じ変更後のストレージ実装を使用した。検索，SQLite，スレッド，結果の受信は実装を直接利用した。クリップボード，プロジェクト公開，バックアップは試験用の代替を用意し，呼び出していない。
- 片方のワーカーを起動し，全件に一致する表題検索で準備した後，8 語の連続送信を 6 回行い，終了した。もう片方でも同じ手順を行った。この比較を先に測る側を入れ替えながら 5 組実施した。方式ごとに計 30 標本を得た。
- 各標本で最後の要求の世代番号と一致する応答を待ち，1,000 件であることを検証した。昇順に並べた標本の 15・16 番目の平均を中央値，29 番目を p95 とした。最初の 100 行の読込や画面描画を含まない。

## 再計測の手順

新規の一時ライブラリを `SqliteStore::open` で初期化して閉じる。次の SQL をその一時 DB に限って実行し，`Library::rebuild_search_index` で索引を作り直す。実データを含むライブラリは使わない。

```sql
WITH RECURSIVE nums(i) AS (
  VALUES(0) UNION ALL SELECT i+1 FROM nums WHERE i<99999
)
INSERT INTO works(citation_key,kind,title,year)
SELECT printf('k%05d',i),'report',printf('Study %05d',i),2000+i%20
FROM nums;
```

以下は試験に使った計時部分を，ワーカーのテスト用関数として抜き出した例。上記の一時 DB を指す `path` を渡す。両実装に同じ条件を使い，返された時間の配列と応答件数を集計する。

```rust
fn measure_bursts(path: PathBuf) -> TestResult<(Vec<f64>, usize)> {
    let (worker, replies) = Worker::start(path)?;
    let submit = |generation, term| {
        let query = Query {
            generation,
            limit: 50,
            ..query(SearchField::Title, term)
        };
        worker.send(Command::Index(query)).map_err(|_| "send failed")
    };
    submit(0, "Study")?;
    let Event::Index { result: Ok(warm), .. } = replies.recv_blocking()? else {
        return Err("warmup failed".into());
    };
    assert_eq!(warm.ids.len(), 100_000);
    let mut samples = Vec::new();
    let mut received = 0;
    for round in 0..6 {
        let terms = ["s", "st", "stu", "stud", "study", "study ", "study 0", "study 00"];
        let start = std::time::Instant::now();
        for (i, term) in terms.into_iter().enumerate() {
            submit(round * 8 + i as u64 + 1, term)?;
        }
        loop {
            let Event::Index { generation, result: Ok(index) } = replies.recv_blocking()? else {
                return Err("index failed".into());
            };
            received += 1;
            if generation == (round + 1) * 8 {
                assert_eq!(index.ids.len(), 1_000);
                samples.push(start.elapsed().as_secs_f64() * 1_000.0);
                break;
            }
        }
    }
    worker.shutdown().map_err(|_| "shutdown failed")?;
    Ok((samples, received))
}
```

## 書込の保全

新しい検索を受け付けたとき，待機中の索引要求だけを置き換える。実行中の索引要求は SQLite に中止を通知し，すでに新しい要求があれば旧結果を破棄する。SQLite がちょうど文の間にいると中止が効かないこともある。中止の通知と次の処理への移行を同じロックで保護し，登録・更新などの書込を中止しない。

別の試験では，同じ 10 万件のデータで表題 `study` の検索を送り，10 ms 後にタグ追加と `study 00` の検索を続けて送った。30 回すべてで最新の 1,000 件と追加後のタグ数が一致し，古い結果の受信は 0 件だった。ワーカー終了後に再接続して 30 件のタグが残っていることと，`PRAGMA quick_check` が `ok` を返すことを確認した。

継続試験では，停止中のワーカーに 100 回の検索と 3 件の登録を送る場合，検索中止の通知先，待ち行列が上限に達したときの受付可否，画面を閉じた後の書込完了を検査する。これらの試験は実行時間のしきい値に依存しない。
