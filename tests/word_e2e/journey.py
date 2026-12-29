"""One new document, two Word processes and an independent saved-state check."""

from pathlib import Path


def exercise(path: Path, launch, inspect, record):
    tags = []

    def check(stage, result):
        record({"stage": stage, "result": result})
        current = result["tags"]
        if result["status"] != "PASS" or current[: len(tags)] != tags:
            raise RuntimeError(
                f"{stage}: unexpected document state or changed citation tags"
            )
        tags[:] = current

    record({"stage": "B1.start"})
    with launch(path, False) as word:
        first = word.info()
        record({"stage": "B1.start", "word": first})
        record({"stage": "B1.blank"})
        check("B1.blank", word.read("", False))
        for i, choice in enumerate("ABA", 1):
            stage = f"B1.cite{i}"
            record({"stage": stage})
            word.act(choice, i)
            check(stage, word.read("ABA"[:i], False))
        for step in ("insert", "update1", "update2"):
            stage = f"B2.{step}"
            record({"stage": stage})
            if step == "insert":
                word.act("insert", 4)
            else:
                word.act("update", 1)
            check(stage, word.read("ABA", True))
        record({"stage": "B3.save"})
        word.save()
        record({"stage": "B3.close"})

    record({"stage": "B3.saved"})
    check("B3.saved", inspect(path))
    record({"stage": "B3.restart"})
    with launch(path, True) as word:
        second = word.info()
        record({"stage": "B3.restart", "word": second})
        if (first["pid"], first["started"]) == (second["pid"], second["started"]):
            raise RuntimeError("B3.restart: Word process was reused")
        record({"stage": "B3.reopened"})
        check("B3.reopened", word.read("ABA", True))
