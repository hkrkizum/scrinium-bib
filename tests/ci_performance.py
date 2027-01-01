"""Allow only explicit performance suites and exact UTC schedules."""

import os
from time import time

SCHEDULES = {"17 18 * * 1,4": "standard", "17 18 * * 6": "weekly"}
CASES = ("L01", "L02", "L03", "M01", "M02")
SUITES = ("quick", "standard", "weekly", "diagnose")


def plan(event, schedule, suite, scenario):
    if event == "schedule" and schedule in SCHEDULES:
        return SCHEDULES[schedule], "L03"
    if event == "workflow_dispatch" and suite in SUITES and scenario in CASES:
        return suite, scenario
    raise ValueError("Unknown performance event or input")


if __name__ == "__main__":
    suite, case = plan(
        os.environ["GITHUB_EVENT_NAME"],
        os.environ["CRON"],
        os.environ["SUITE"],
        os.environ["SCENARIO"],
    )
    with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
        print(f"SCRINIUM_PERF_STARTED_UTC={int(time())}", file=env)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        print(f"suite={suite}", file=out)
        print(f"scenario={case}", file=out)
