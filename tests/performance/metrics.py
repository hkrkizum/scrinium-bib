"""Legacy retention field used only by the manuscript screen benchmark."""

from math import isfinite
from statistics import median


def valid(value):
    return type(value) in (int, float) and isfinite(value) and value >= 0


def retention(samples, children):
    """Describe RSS after warmup. A growth pattern alone cannot prove a leak."""
    report = {"pattern": "insufficient", "children_after_close": any(children)}
    if len(samples) < 16 or not all(map(valid, samples)):
        return report
    # Ignore the first quarter: only the initial opening exercises zoom and saves.
    n = len(samples)
    blocks = [median(samples[n * i // 4 : n * (i + 1) // 4]) for i in range(1, 4)]
    drift = blocks[-1] - blocks[0]
    if max(blocks) - min(blocks) <= 2:
        pattern = "stable"
    elif blocks[0] < blocks[1] < blocks[2]:
        pattern = "growing"
    else:
        pattern = "variable"
    return {
        **report,
        "pattern": pattern,
        "post_warmup_medians_mib": [round(x, 2) for x in blocks],
        "tail_drift_mib": round(drift, 2),
    }
