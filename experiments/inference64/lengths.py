import math
import os
import sqlite3
import statistics
from pathlib import Path

from tokenizers import Tokenizer

t = Tokenizer.from_file(str(Path(os.environ["E5_DIR"]) / "tokenizer.json"))
t.no_padding()
t.no_truncation()
db = sqlite3.connect(
    Path(os.environ["OA_DB"]).resolve().as_uri() + "?mode=ro&immutable=1", uri=True
)


def fragments(text, width=504):
    for col in text.split("\x0c"):
        i = 0
        while i < len(col):
            if col[i].isspace():
                i += 1
                continue
            end = min(len(col), i + width)
            if end < len(col):
                end = next(
                    (
                        p
                        for p in range(end - 1, i + width * 3 // 4 - 1, -1)
                        if col[p].isspace()
                    ),
                    end,
                )
            yield col[i:end]
            if end >= len(col):
                break
            i = max(i + 1, end - width // 8)


def tokens(s):
    return len(t.encode("passage: " + s, add_special_tokens=True).ids)


def groups(v, n):
    return [v[i : i + n] for i in range(0, len(v), n)]


def report(label, windows):
    raw = [x for w in windows for x in w]
    windows = [[min(x, 512) for x in w] for w in windows if w]
    a = sorted(min(x, 512) for x in raw)
    print(
        label,
        len(raw),
        sum(a),
        "over512",
        sum(x > 512 for x in raw),
        "p50",
        statistics.median(a),
        "p95",
        a[math.ceil(0.95 * len(a)) - 1],
        "windows",
        len(windows),
    )
    for batch in [4, 8, 16]:
        for order in [False, True]:
            gs = [g for w in windows for g in groups(sorted(w) if order else w, batch)]
            shapes = [len(g) * [max(g)] for g in gs]
            slots = sum(map(sum, shapes))
            print(
                batch,
                order,
                "steps",
                len(gs),
                "padded slots",
                slots,
                "waste%",
                round((1 - sum(a) / slots) * 100, 2),
                "relative attention",
                round(sum(len(g) * max(g) ** 2 for g in gs) / sum(x * x for x in a), 3),
            )


report(
    "paper",
    groups(
        [
            tokens((x + " " + (y or "")).strip())
            for x, y in db.execute("select title,abstract from papers order by id")
        ],
        128,
    ),
)
pdf = {}
for k, s in db.execute("select paper_id,text from pages order by paper_id,page"):
    pdf.setdefault(k, []).extend(tokens(x) for x in fragments(s))
report("pdf", [g for w in pdf.values() for g in groups(w, 128)])
