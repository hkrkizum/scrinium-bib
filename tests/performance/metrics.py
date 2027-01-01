"""Pure performance calculations shared by screen benchmarks and CI."""

from math import ceil, isfinite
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


def distribution(values):
    if not values or not all(map(valid, values)):
        raise ValueError("invalid timing samples")
    return {
        "n": len(values),
        "median_ms": median(values),
        "p95_ms": sorted(values)[ceil(len(values) * 0.95) - 1],
        "p95_reference_only": len(values) < 30,
    }


def comparison(observed, conditions, baseline):
    base = baseline or {}
    medians = base.get("medians_ms", [])
    reference = median(medians) if medians and all(map(valid, medians)) else None
    row = {"status": "not_comparable", "baseline_ms": reference}
    if not reference or len(medians) < 5 or base.get("conditions") != conditions:
        return row
    change = observed["median_ms"] - reference
    over = change > base.get("absolute_ms", 5) and change > reference * base.get(
        "relative", 0.2
    )
    return {**row, "delta_ms": round(change, 4), "status": "warn" if over else "ok"}


def evaluate(data, requested):
    """Evaluate closed operations, never mask failed verification with a timing warning."""
    resources = data.get("resources", {})
    samples = data.get("app_after_each_close_mib", [])
    children = data.get("children_after_each_close", [])
    memory = retention(samples, children)
    status, reason = "pass", "lifecycle_verified"
    if data.get("correct") is False:
        status, reason = "fail", "unexpected_result"
    elif any(
        resources.get(k)
        for k in ("remaining_subscriptions", "owned_workers_after_deadline")
    ):
        status, reason = "fail", "resource_after_deadline"
    elif (
        data.get("cycles_completed") != requested
        or len(samples) != requested
        or len(children) != requested
        or not all(map(valid, children + samples))
        or any(
            resources.get(k) != 0
            for k in ("remaining_subscriptions", "owned_workers_after_deadline")
        )
    ):
        status, reason = "error", "incomplete_observation"
    elif requested >= 16 and memory["pattern"] == "insufficient":
        status, reason = "error", "missing_memory"
    elif memory["pattern"] == "growing" or memory["children_after_close"]:
        status, reason = "warn", "investigate_retention"
    return {
        "status": status,
        "reason": reason,
        "memory": {"metric": "app_rss_anon", "live_heap_bytes": None, **memory},
        "resources": resources,
    }
