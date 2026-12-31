"""Offline CPU encoder for a frozen open-access corpus. No network access required."""

import argparse
import hashlib
import json
import math
import os
import resource
import sqlite3
import statistics
import time
from contextlib import closing
from pathlib import Path

# Publisher revisions. E5 files are from the onnx/ directory.
REVISIONS = {
    "specter2_base": "3447645e1def9117997203454fa4495937bfbd83",
    "specter2": "2081559630a80fc5851d8f798a05ba81e9468089",
    "specter2_adhoc_query": "3f4448817028388648a74349ece07af4518ec5bd",
    "base": "d128750597153bb5987e10b1c3493a34e5a4502a",
    "e5": "614241f622f53c4eeff9890bdc4f31cfecc418b3",
}
FILE_SHA256 = {
    "specter2_base/pytorch_model.bin": "801eda968fad1752fe846a8e572bfdc25202be85544680dda4c99f4589646ebc",
    "specter2_base/config.json": "6d9d68ca2bfeca756fd807e7c81e8e9d3203d8a002dff19cc42b29edd48e8802",
    "specter2_base/tokenizer.json": "fcd3fffca5d8fcc0d5863406f5f491293c1e4658ed503f424a30324b70533c0d",
    "specter2/pytorch_adapter.bin": "5b6105714f78b294daa7e2d181134df12f0acb7a4ec7c1e3c13e512c908db94a",
    "specter2/adapter_config.json": "1065ad610a661c5169f05d81040fe14429d2cc7ecdf83ed654dca4a62aaf9a8c",
    "specter2_adhoc_query/pytorch_adapter.bin": "c369a7a0d08c82d694f6d1dbdd824415e8c6c98e4317d87e65080fd9a73da0a1",
    "specter2_adhoc_query/adapter_config.json": "106790bd59cf09ce2f8e16b946828a5ea6c3b7112ac9df86996136c50f5c21e6",
    "e5/model_qint8_avx512_vnni.onnx": "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
    "e5/model.onnx": "ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665",
    "e5/tokenizer.json": "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
    "base/model.onnx": "84a4d426f7e87a6bf5bf195f0bae2c4a7d15f675b23ca96f42fab8326d7a77aa",
    "base/model_qint8_avx512_vnni.onnx": "2523551878658b305550d8759443822dbfda9ed9c8012ef2c354ba2c5b9de503",
    "base/tokenizer.json": "62c24cdc13d4c9952d63718d6c9fa4c287974249e16b7ade6d5a85e7bbb75626",
}
E5 = {
    "e5-int8": "e5/model_qint8_avx512_vnni.onnx",
    "e5-fp32": "e5/model.onnx",
    "e5-base-fp32": "base/model.onnx",
    "e5-base-int8": "base/model_qint8_avx512_vnni.onnx",
}
MODELS = ("specter2", "e5-int8", "e5-fp32")
ALL_MODELS = ("specter2", *E5)
TOPICS = Path(__file__).with_name("topics.json")


def dimensions(model):
    return 768 if model == "specter2" or E5[model].startswith("base/") else 384


def tokenizer(model):
    return Path(E5[model]).with_name("tokenizer.json").as_posix()


def paper_roles(model, task):
    roles = ["document"] if model == "specter2" else ["query", "passage"]
    if task == "papers":
        return roles
    if task not in roles:
        raise ValueError(f"Invalid paper role {task} for {model}")
    return [task]


def verify(root, name):
    with (root / name).open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != FILE_SHA256[name]:
            raise ValueError(f"SHA-256 mismatch: {name}")


def check_files(root, model):
    if model == "specter2":
        names = {name for name in FILE_SHA256 if name.startswith("specter2")}
        # The adapter loader may search directories for alternate formats.
        for directory in ("specter2", "specter2_base", "specter2_adhoc_query"):
            for entry in (root / directory).iterdir():
                if entry.relative_to(root).as_posix() not in names:
                    raise ValueError(f"Unexpected model file: {entry.name}")
    else:
        names = {E5[model], tokenizer(model)}
    for name in names:
        verify(root, name)
    return sum((root / name).stat().st_size for name in names)


def digest(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def document(paper, role):
    if role == "document":
        return paper["title"] + "[SEP]" + paper["abstract"]
    if role in ("query", "passage"):
        return role + ": " + paper["title"] + " " + paper["abstract"]
    raise ValueError(role)


def question(model, prompt):
    return prompt if model == "specter2" else "query: " + prompt


def read_only(path):
    db = sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)
    db.row_factory = sqlite3.Row
    return db


def load_papers(path):
    with closing(read_only(path)) as db:
        papers = list(
            db.execute(
                "SELECT id,pmcid,field,doi,title,abstract FROM papers ORDER BY id"
            )
        )
    for key in ("id", "pmcid", "doi"):
        values = [
            p[key].strip().lower() if isinstance(p[key], str) else p[key]
            for p in papers
        ]
        if not all(values) or len(set(values)) != len(papers):
            raise ValueError(f"Missing or repeated {key}")
    if not papers or not all(p["title"] and p["abstract"] for p in papers):
        raise ValueError("Missing papers or incomplete source")
    return papers


def initialize(db):
    db.executescript("""
    CREATE TABLE IF NOT EXISTS embeddings(
        paper_id INTEGER NOT NULL, model TEXT NOT NULL, role TEXT NOT NULL,
        pmcid TEXT NOT NULL, input_sha256 TEXT NOT NULL, dimensions INTEGER NOT NULL,
        vector BLOB NOT NULL CHECK(length(vector) = 4 * dimensions),
        PRIMARY KEY(paper_id, model, role));
    CREATE TABLE IF NOT EXISTS embedding_runs(
        model TEXT NOT NULL, role TEXT NOT NULL, metadata TEXT NOT NULL,
        PRIMARY KEY(model, role));
    CREATE TABLE IF NOT EXISTS query_embeddings(
        topic TEXT NOT NULL, lang TEXT NOT NULL, model TEXT NOT NULL,
        query TEXT NOT NULL, input_sha256 TEXT NOT NULL, dimensions INTEGER NOT NULL,
        vector BLOB NOT NULL CHECK(length(vector) = 4 * dimensions),
        PRIMARY KEY(topic, lang, model));
    """)


def stats(values):
    return {
        "p50": round(statistics.median(values), 4),
        "p95": round(sorted(values)[math.ceil(len(values) * 0.95) - 1], 4),
        "sum": round(sum(values), 4),
    }


def ms(start):
    return round((time.perf_counter_ns() - start) / 1e6, 4)


def peak():
    return round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024, 2)


class Specter:
    dimensions = 768

    def __init__(self, root):
        import torch
        from adapters import AutoAdapterModel
        from tokenizers import Tokenizer

        torch.set_num_threads(1)
        self.torch = torch
        self.tokenizer = Tokenizer.from_file(str(root / "specter2_base/tokenizer.json"))
        self.net, status = AutoAdapterModel.from_pretrained(
            str(root / "specter2_base"),
            local_files_only=True,
            trust_remote_code=False,
            output_loading_info=True,
            use_safetensors=False,
            weights_only=True,
        )
        if any(status.values()):
            raise ValueError(status)
        for name in ("specter2", "specter2_adhoc_query"):
            status = {}
            self.net.load_adapter(
                str(root / name),
                source="local",
                load_as=name,
                set_active=True,
                loading_info=status,
            )
            if any(status.values()):
                raise ValueError(status)
        self.net.eval()

    def select(self, role):
        expected = "specter2" if role == "document" else "specter2_adhoc_query"
        self.net.set_active_adapters(expected)
        active = self.net.active_adapters
        if active is None or active.flatten() != {expected}:
            raise ValueError(f"Wrong adapter for {role}")

    def vector(self, tokens):
        with self.torch.inference_mode():
            output = self.net(
                input_ids=self.torch.tensor([tokens.ids]),
                attention_mask=self.torch.tensor([tokens.attention_mask]),
            )
            return output.last_hidden_state[0, 0, :].numpy()


class E5Encoder:
    def __init__(self, root, model):
        import numpy as np
        import onnxruntime as ort
        from tokenizers import Tokenizer

        self.np = np
        self.dimensions = dimensions(model)
        self.tokenizer = Tokenizer.from_file(str(root / tokenizer(model)))
        options = ort.SessionOptions()
        options.intra_op_num_threads = 1
        options.inter_op_num_threads = 1
        self.net = ort.InferenceSession(
            str(root / E5[model]), options, providers=["CPUExecutionProvider"]
        )
        self.names = [entry.name for entry in self.net.get_inputs()]

    def select(self, role):
        # Role-specific prefixes are applied to the input text.
        pass

    def vector(self, tokens):
        values = {
            "input_ids": tokens.ids,
            "attention_mask": tokens.attention_mask,
            "token_type_ids": tokens.type_ids,
        }
        batch = {
            key: self.np.array([values[key]], dtype=self.np.int64) for key in self.names
        }
        states = self.net.run(None, batch)[0]
        vector = states[0, batch["attention_mask"][0].astype(bool)].mean(axis=0)
        return vector / self.np.linalg.norm(vector)


def infer(net, items, role):
    import numpy as np

    net.select(role)
    results = []
    durations = []
    cpu = []
    lengths = []
    truncated = unknown = 0
    for key, text in items:
        begin_cpu = time.process_time_ns()
        start = time.perf_counter_ns()
        tokens = net.tokenizer.encode(text)
        vector = net.vector(tokens)
        durations.append(ms(start))
        cpu.append((time.process_time_ns() - begin_cpu) / 1e6)
        if (
            vector.shape != (net.dimensions,)
            or not np.all(np.isfinite(vector))
            or np.linalg.norm(vector) == 0
        ):
            raise ValueError(f"Invalid embedding for {key[0]}")
        results.append(
            (*key, digest(text), len(vector), vector.astype("<f4").tobytes())
        )
        lengths.append(len(tokens.ids))
        truncated += bool(tokens.overflowing)
        unknown += sum(word in ("[UNK]", "<unk>") for word in tokens.tokens)
        if len(results) % 50 == 0:
            print(role, len(results), flush=True)
    return results, {
        "n": len(results),
        "wall_ms": stats(durations),
        "cpu_ms": stats(cpu),
        "tokens": stats(lengths),
        "truncated": truncated,
        "unknown_tokens": unknown,
        "peak_mib": peak(),
    }


def run(args):
    if args.output.resolve() == args.corpus.resolve():
        raise ValueError("Embeddings need a separate output database")
    papers = load_papers(args.corpus)
    model = args.model
    roles = [] if args.task == "questions" else paper_roles(model, args.task)
    family = "specter2" if model == "specter2" else Path(E5[model]).parent.name
    start = time.perf_counter_ns()
    size = check_files(args.weights, model)
    meta = {
        "bytes": size,
        "verify_ms": ms(start),
        "revisions": {
            name: rev for name, rev in REVISIONS.items() if name.startswith(family)
        },
    }
    start = time.perf_counter_ns()
    net = (
        Specter(args.weights) if model == "specter2" else E5Encoder(args.weights, model)
    )
    net.tokenizer.enable_truncation(max_length=512)
    net.tokenizer.no_padding()
    meta.update({"startup_ms": ms(start), "startup_peak_mib": peak()})
    groups = {}
    if roles:
        for role in roles:
            groups[role] = [
                ((p["id"], model, role, p["pmcid"]), document(p, role)) for p in papers
            ]
        table = "embeddings"
    else:
        topics = json.loads(TOPICS.read_text(encoding="utf-8"))
        for lang in ("en", "ja"):
            groups["short_" + lang] = [
                ((t["id"], lang, model, t[lang]), question(model, t[lang]))
                for t in topics
            ]
        table = "query_embeddings"
        meta["topics_sha256"] = digest(TOPICS.read_text(encoding="utf-8"))
    with closing(sqlite3.connect(args.output)) as db:
        initialize(db)
        for role, items in groups.items():
            rows, info = infer(net, items, role)
            with db:
                db.executemany(f"INSERT INTO {table} VALUES(?,?,?,?,?,?,?)", rows)
                db.execute(
                    "INSERT INTO embedding_runs VALUES(?,?,?)",
                    (model, role, json.dumps(meta | info)),
                )
            print(model, role, json.dumps(meta | info), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("weights", type=Path)
    parser.add_argument("model", choices=ALL_MODELS)
    parser.add_argument("task", choices=["papers", "questions", "query", "passage"])
    os.environ.update(
        OMP_NUM_THREADS="1",
        OPENBLAS_NUM_THREADS="1",
        MKL_NUM_THREADS="1",
        TOKENIZERS_PARALLELISM="false",
        HF_HUB_OFFLINE="1",
        TRANSFORMERS_OFFLINE="1",
        TORCH_FORCE_WEIGHTS_ONLY_LOAD="1",
    )
    run(parser.parse_args())
