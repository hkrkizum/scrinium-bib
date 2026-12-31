"""Isolated CPU encoder. Only the parent supplies text and local model files."""

import hashlib
import json
import math
import os
import sys
from pathlib import Path


class Rejected(ValueError):
    """Only these fixed messages may cross the process boundary."""


def verified(path, digest):
    path = Path(path)
    if not path.is_absolute() or not path.is_file() or path.stat().st_size >= 2**31:
        raise Rejected("Expected an absolute path to a local file below 2 GiB")
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise Rejected("File SHA-256 mismatch")
    return data


def varint(data, start):
    value = 0
    for i in range(start, min(len(data), start + 10)):
        byte = data[i]
        value |= (byte & 127) << (7 * (i - start))
        if byte < 128:
            return value, i + 1
    raise Rejected("Invalid ONNX varint")


def fields(data):
    # Walk length-delimited protobuf fields without copying tensor payloads.
    pos = 0
    while pos < len(data):
        key, pos = varint(data, pos)
        wire = key & 7
        tag = key >> 3
        if not 0 < tag < 2**29 or wire not in (0, 1, 2, 5):
            raise Rejected("Invalid ONNX field")
        if wire == 0:
            value, pos = varint(data, pos)
        else:
            if wire == 2:
                size, pos = varint(data, pos)
            else:
                size = 8 if wire == 1 else 4
            if pos + size > len(data):
                raise Rejected("Truncated ONNX field")
            value = data[pos : pos + size]
            pos += size
        yield tag, value


def tensor_type(data):
    kind = None
    for tag, value in fields(data):
        if tag == 2:
            kind = value
        if tag == 13 or (tag == 14 and value != 0):
            raise Rejected("External ONNX data is not supported")
    # FLOAT, UINT8, INT8 and the integer/bool constants used by token encoders.
    if kind not in (1, 2, 3, 6, 7, 9):
        raise Rejected("Unsupported ONNX tensor type")
    return kind


def operator(data):
    name = None
    for tag, value in fields(data):
        if tag == 4:
            if not isinstance(value, memoryview) or len(value) > 256:
                raise Rejected("Invalid ONNX operator")
            name = bytes(value)
        if tag == 7 and value not in (b"", b"ai.onnx", b"com.microsoft"):
            raise Rejected("Custom operators are not supported")
        if tag == 5:
            for attr, item in fields(value):
                if attr == 5:
                    tensor_type(item)
                if attr in (6, 10, 11, 22, 23):
                    raise Rejected("Nested graphs and tensor lists are not supported")
    if not name:
        raise Rejected("Missing ONNX operator")
    return name


def check_graph(blob, precision):
    # Inspect the declared graph, never metadata strings. The runtime validates
    # its schema and actual inputs. Limit support to single-graph encoders.
    operators = set()
    types = set()
    graphs = 0
    for tag, value in fields(memoryview(blob)):
        if tag in (20, 25):
            raise Rejected("ONNX training graphs and functions are not supported")
        if tag == 7:
            graphs += 1
            for item, data in fields(value):
                if item == 1:
                    operators.add(operator(data))
                if item == 5:
                    types.add(tensor_type(data))
                if item == 15:
                    raise Rejected("Sparse ONNX tensors are not supported")
    if graphs != 1 or not operators:
        raise Rejected("Expected one ONNX encoder graph")
    low_bits = bool(types & {2, 3})
    quantized = bool(
        operators
        & {b"MatMulInteger", b"QLinearMatMul", b"DequantizeLinear", b"QAttention"}
    )
    if precision == "int8" and low_bits and quantized:
        return
    if precision == "fp32" and 1 in types and not low_bits and not quantized:
        return
    raise Rejected("Unexpected ONNX weight precision")


def normalize(vector, dimension):
    norm = math.hypot(*vector)
    if len(vector) != dimension or not math.isfinite(norm) or norm <= 0:
        raise Rejected("Invalid model vector")
    return [float(x) / norm for x in vector]


def peak_mib():
    if sys.platform not in ("linux", "darwin"):
        return 0
    import resource

    scale = 1024 if sys.platform == "linux" else 1024**2
    return math.ceil(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / scale)


class Encoder:
    def __init__(self, config):
        os.environ.update(
            OPENBLAS_NUM_THREADS="1",
            OMP_NUM_THREADS="1",
            TOKENIZERS_PARALLELISM="false",
        )
        import numpy as np
        import onnxruntime as ort
        from tokenizers import Tokenizer

        self.np = np
        self.dimension = config["dimension"]
        self.pooling = config["pooling"]
        self.batch = config["batch"]
        if self.pooling not in ("mean", "cls") or self.batch < 1 or self.dimension < 1:
            raise Rejected("Invalid inference options")
        self.tokenizer = Tokenizer.from_buffer(
            verified(config["tokenizer"], config["tokenizer_sha256"])
        )
        self.tokenizer.enable_truncation(max_length=config["max_length"])
        self.tokenizer.no_padding()
        data = verified(config["model"], config["model_sha256"])
        check_graph(data, config["precision"])
        # Dynamic INT8 scales can depend on adjacent samples. Keep each input
        # independent of its neighbours, including after resuming an index.
        if config["precision"] == "int8":
            self.batch = 1
        options = ort.SessionOptions()
        options.intra_op_num_threads = config["threads"]
        options.inter_op_num_threads = 1
        options.log_severity_level = 4
        self.session = ort.InferenceSession(
            data, options, providers=["CPUExecutionProvider"]
        )
        self.inputs = [field.name for field in self.session.get_inputs()]
        if "input_ids" not in self.inputs or not set(self.inputs).issubset(
            {"input_ids", "attention_mask", "token_type_ids"}
        ):
            raise Rejected("Unsupported model inputs")
        pad = self.tokenizer.token_to_id("<pad>")
        if pad is None:
            pad = self.tokenizer.token_to_id("[PAD]")
        if pad is None or "attention_mask" not in self.inputs:
            self.batch = 1
        if self.batch > 1:
            self.tokenizer.enable_padding(pad_id=pad)

    def encode(self, texts):
        if (
            not isinstance(texts, list)
            or not texts
            or not all(isinstance(t, str) and t.strip() for t in texts)
        ):
            raise Rejected("Expected a non-empty batch of texts")
        result = []
        for start in range(0, len(texts), self.batch):
            tokens = self.tokenizer.encode_batch(texts[start : start + self.batch])
            fields = {
                "input_ids": [t.ids for t in tokens],
                "attention_mask": [t.attention_mask for t in tokens],
                "token_type_ids": [t.type_ids for t in tokens],
            }
            feed = {
                k: self.np.array(fields[k], dtype=self.np.int64) for k in self.inputs
            }
            states = self.session.run(None, feed)[0]
            if states.shape != (*feed["input_ids"].shape, self.dimension):
                raise Rejected("Unexpected model output shape")
            for token, row in zip(tokens, states, strict=True):
                if not any(token.attention_mask) or not self.np.isfinite(row).all():
                    raise Rejected("Invalid model output")
                vector = row[0]
                if self.pooling == "mean":
                    vector = row[self.np.asarray(token.attention_mask, bool)].mean(
                        axis=0
                    )
                result.append(normalize(vector, self.dimension))
        return result


def reply(**message):
    print(json.dumps(message, allow_nan=False, separators=(",", ":")), flush=True)


def main():
    try:
        stream = sys.stdin.buffer
        encoder = Encoder(json.loads(stream.readline()))
        encoder.encode(["test"])
        reply(ready=True, backend="python-ort", peak_mib=peak_mib())
        for request in stream:
            reply(vectors=encoder.encode(json.loads(request)["texts"]))
    except Rejected as exc:
        reply(error=str(exc))
    except ImportError:
        reply(error="Install NumPy, tokenizers and ONNX Runtime for this Python")
    except MemoryError:
        reply(error="Out of memory")
    # The tokenizer raises plain Exception. Never forward library exceptions
    # containing local paths or document text to the command channel.
    except Exception:  # noqa: BLE001
        reply(error="Unable to run this ONNX encoder or tokenizer")


if __name__ == "__main__":
    main()
