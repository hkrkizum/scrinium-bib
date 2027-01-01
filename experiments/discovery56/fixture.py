"""Create a deterministic five-dimensional search fixture in a new directory."""

import argparse
import hashlib
from pathlib import Path

import onnx
from onnx import TensorProto, helper
from tokenizers import Tokenizer, models, normalizers, pre_tokenizers

# Preserve the token IDs used by the offline switch and resume tests.
# Each word maps to a topic. -1 gives prefix and padding tokens little weight.
TOPICS = {
    "[PAD]": -1,
    "[UNK]": 4,
    "sleep": 0,
    "memory": 0,
    "insomnia": 0,
    "depression": 1,
    "anxiety": 1,
    "psychiatry": 1,
    "running": 2,
    "exercise": 2,
    "training": 2,
    "machine": 3,
    "learning": 3,
    "boreal": 2,
    "alpine": 0,
    "\u7761\u7720": 0,
    "\u904b\u52d5": 2,
    "[SEP]": -1,
    "query": -1,
    "passage": -1,
    ":": -1,
    "test": 4,
}
DIMENSION = 5


def save_tokenizer(path: Path) -> None:
    vocab = {word: i for i, word in enumerate(TOPICS)}
    tokenizer = Tokenizer(models.WordLevel(vocab, unk_token="[UNK]"))
    tokenizer.normalizer = normalizers.Lowercase()
    tokenizer.pre_tokenizer = pre_tokenizers.Whitespace()
    tokenizer.save(str(path))


def save_model(path: Path) -> None:
    values = [
        1.0 if topic == axis else 0.001
        for topic in TOPICS.values()
        for axis in range(DIMENSION)
    ]
    weights = helper.make_tensor(
        "W", TensorProto.FLOAT, [len(TOPICS), DIMENSION], values
    )
    shape = ["batch", "sequence"]
    inputs = [
        helper.make_tensor_value_info(name, TensorProto.INT64, shape)
        for name in ("input_ids", "attention_mask")
    ]
    output = helper.make_tensor_value_info(
        "last_hidden_state", TensorProto.FLOAT, [*shape, DIMENSION]
    )
    gather = helper.make_node(
        "Gather", ["W", "input_ids"], ["last_hidden_state"], axis=0
    )
    graph = helper.make_graph([gather], "Demo", inputs, [output], initializer=[weights])
    model = helper.make_model(
        graph, ir_version=9, opset_imports=[helper.make_opsetid("", 16)]
    )
    onnx.checker.check_model(model)
    onnx.save(model, str(path))


def create(folder: Path) -> None:
    folder.mkdir()
    model = folder / "model.onnx"
    tokenizer = folder / "tokenizer.json"
    save_model(model)
    save_tokenizer(tokenizer)
    profile = f"""name = "Tiny5"
revision = "synthetic-1"
model = "model.onnx"
tokenizer = "tokenizer.json"
model_sha256 = "{hashlib.sha256(model.read_bytes()).hexdigest()}"
tokenizer_sha256 = "{hashlib.sha256(tokenizer.read_bytes()).hexdigest()}"
dimension = {DIMENSION}
max_length = 512
precision = "fp32"
pooling = "mean"
normalization = "l2"
distance = "cosine"
query_prefix = "query: "
passage_prefix = "passage: "
recommendation_prefix = "query: "
threads = 1
batch = 2
"""
    (folder / "model.toml").write_text(profile, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="New output directory")
    try:
        create(parser.parse_args().folder)
    except FileExistsError:
        parser.error("Output path already exists")
