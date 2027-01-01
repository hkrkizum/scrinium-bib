"""Run the repository and per-crate policies from the repository root."""

import argparse
import json
import subprocess
import tomllib
from graphlib import CycleError, TopologicalSorter
from pathlib import Path
from tempfile import TemporaryDirectory


def workspaces():
    """The runtime, model and GUI have dedicated semantic checks."""
    root = Path("Cargo.toml")
    members = tomllib.loads(root.read_text())["workspace"]["members"]
    yield root, [Path(member).name for member in members]
    for manifest in sorted(Path("crates").glob("*/Cargo.toml")):
        directory = manifest.parent
        if (
            directory.name not in {"reference-runtime", "scrinium-bib"}
            and directory.as_posix() not in members
        ):
            yield manifest, [directory.name]


def bylaw_config(manifest, names):
    config = f"""version = 1
[analysis]
manifest_path = {json.dumps(str(manifest.resolve()))}
packages = {json.dumps(names)}
target_kinds = ["library", "binary"]
incomplete = "deny"

[[rule]]
id = "workspace-cycles"
kind = "no-cycles"
within = {json.dumps(names)}
grouping = "crates"
scope = "actual"
"""
    # v0.1.1 has no edge dump. A reporting-only rule returns the resolved
    # evidence for every local edge, including cycles through the crate root.
    for name in names:
        binaries = sorted((Path("crates") / name / "src/bin").glob("*.rs"))
        targets = [name, *(p.stem for p in binaries)]
        modules = [t.replace("-", "_") + "::**" for t in targets]
        config += f"""
[selectors.{name}]
modules = {json.dumps(modules)}

[[rule]]
id = "{name}-edges"
kind = "forbid-dependencies"
from = "{name}"
to = "{name}"
scope = "actual"
severity = "info"
"""
    return config


def substantive(evidence):
    # pub(super) and pub(crate) appear as bare paths. A real type or call on
    # the same edge still counts. Mille and syn also check re-export paths.
    return evidence["kind"] != "re-export" and not (
        evidence["kind"] in ("path", "use")
        and evidence["description"] in ("super", "self", "crate")
    )


def check_modules(name, edges, allowed):
    def layer(module):
        target, _, submodule = module.partition("::")
        if target != name.replace("-", "_"):
            return target.replace("_", "-")
        return submodule.partition("::")[0] or "root"

    if not edges:
        raise ValueError(f"No module edges for {name}. Check targets and selectors.")
    graph = TopologicalSorter()
    count = 0
    for edge in edges:
        if not any(map(substantive, edge["evidence"])):
            continue
        origin, target = (
            edge[key]["id"].split("::", 1)[1] for key in ("origin", "target")
        )
        if origin == target:
            continue
        graph.add(origin, target)
        count += 1
        source, dest = layer(origin), layer(target)
        if source != dest and dest not in allowed[source]:
            raise ValueError(
                f"{name}: {source} -> {dest} forbidden ({origin} -> {target})"
            )
    try:
        graph.prepare()
    except CycleError as exc:
        raise ValueError(
            f"{name} module cycle: {' -> '.join(reversed(exc.args[1]))}"
        ) from exc
    return count


def check_workspace(manifest, names):
    print(f"cargo-bylaw: {manifest}", flush=True)
    with TemporaryDirectory() as folder:
        config = Path(folder) / "bylaw.toml"
        config.write_text(bylaw_config(manifest, names))
        result = subprocess.run(
            ["cargo", "bylaw", "check", "--config", config, "--format", "json"],
            stdout=subprocess.PIPE,
            check=False,
        )
    result.check_returncode()
    report = json.loads(result.stdout)["report"]
    if report["analysis_diagnostics"]:
        raise ValueError(report["analysis_diagnostics"])
    rules = {r["rule_id"]: r["violations"] for r in report["rule_results"]}
    if rules["workspace-cycles"]:
        raise ValueError(rules["workspace-cycles"])
    for name in names:
        policy = Path("crates") / name / "mille.toml"
        allowed = {
            l["name"]: l["allow"] for l in tomllib.loads(policy.read_text())["layers"]
        }
        count = check_modules(name, rules[f"{name}-edges"], allowed)
        print(f"  {name}: {count} module edges checked", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tool", choices=("mille", "bylaw"))
    if parser.parse_args().tool == "mille":
        for directory in [
            Path("."),
            *(p.parent for p in sorted(Path("crates").glob("*/Cargo.toml"))),
        ]:
            print(f"Mille: {directory}", flush=True)
            subprocess.run(
                ["mille", "check", "--fail-on", "warning"], cwd=directory, check=True
            )
    else:
        for manifest, names in workspaces():
            check_workspace(manifest, names)


if __name__ == "__main__":
    main()
