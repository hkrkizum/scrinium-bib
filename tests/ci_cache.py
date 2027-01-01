"""One Cargo environment per Nix profile and observable cache restores on CI."""

import os
import sys
from pathlib import Path
from time import monotonic


def environment(profile):
    if profile not in {"desktop", "cross"}:
        raise ValueError("unrecognized shell")
    # All nonempty CARGO* variables affect both rust-cache lookup keys.
    return {
        "CARGO_BUILD_JOBS": "2" if profile == "desktop" else "4",
        "CARGO_INCREMENTAL": "0",
        "CARGO_TERM_COLOR": "always",
    }


def compiled(root):
    # rust-cache reports false for both a miss and a prefix restore. Look only
    # in Cargo outputs, never in registries, the Nix store or fixture data.
    for target in (root / "target", *root.glob("crates/*/target")):
        if (
            target.is_dir()
            and not target.is_symlink()
            and (any(target.rglob("*.rlib")) or any(target.rglob("*.rmeta")))
        ):
            return True
    return False


def report(env, end, dependencies):
    def elapsed(start, stop):
        if not start or not stop or float(stop) < float(start):
            return "—"
        return f"{float(stop) - float(start):.1f}"

    nix = env["NIX_RESULT"]
    if nix == "success":
        if env["NIX_RESTORED"]:
            nix = "Hit"
        else:
            nix = {"true": "Lookup hit only", "false": "Miss"}.get(
                env["NIX_LOOKUP"], "Unknown"
            )
    cargo = env["RESTORE_RESULT"]
    evidence = "—"
    if cargo == "success":
        cargo = {"true": "Exact hit", "false": "Exact miss"}.get(
            env["RESTORE_EXACT"], "Unknown"
        )
        if env["CLEAN"] != "true":
            evidence = "Already present or not inspected"
        elif dependencies:
            evidence = "Compiled dependencies restored"
        else:
            evidence = "No compiled dependencies observed"
    return "\n".join(
        [
            "### Dependency cache",
            "",
            "| Restore action | Key | Elapsed (s) | Cargo target files |",
            "| --- | --- | ---: | --- |",
            f"| Nix | {nix} | {elapsed(env['START'], env['RESTORE_START'])} | — |",
            f"| Cargo | {cargo} | {elapsed(env['RESTORE_START'], end)} | {evidence} |",
            "",
            "An exact miss can restore a previous dependency set. See the setup log for the matched key.",
            "Durations include metadata and shell setup within each action, excluding post-job saves.",
        ]
    )


def main(stage):
    if stage == "report":
        end = monotonic()
        result = report(os.environ, end, compiled(Path.cwd()))
        print(result)
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(result, file=summary)
        return
    if stage == "start":
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
            for key, value in environment(os.environ["PROFILE"]).items():
                print(f"{key}={value}", file=env)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        if stage == "cargo":
            clean = not compiled(Path.cwd())
            print(f"clean={str(clean).lower()}", file=output)
        print(f"start={monotonic()}", file=output)


if __name__ == "__main__":
    main(sys.argv[1])
