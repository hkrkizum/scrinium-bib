"""Drive the v0.8.0 acceptance cases with Rust's NLM output and an isolated host."""


def validate(plans, titles):
    # Do not use the engine's own results as the only oracle.
    expected = [[1, "(1)"], [2, "(2)"], [3, "(1)"]]
    if len(plans) != 3 or len(titles) != 2:
        raise ValueError("Expected three citation sites and two works")
    for count, plan in enumerate(plans, 1):
        if plan["citations"] != expected[:count]:
            raise ValueError("Unexpected NLM citation numbers or site IDs")
        refs = plan["bibliography"]
        if [key for key, _ in refs] != [1, 2][:count]:
            raise ValueError("Unexpected cited works")
        for i, (_, text) in enumerate(refs):
            if "\n" in text or text.count(titles[i]) != 1 or titles[1 - i] in text:
                raise ValueError("Unexpected or duplicate bibliography entry")


def exercise(plans, titles, path, launch, inspect, report=print):
    validate(plans, titles)
    ranges = {}

    def check(step, state, *, ordered=False):
        text, marks = state
        if text != "\n".join(ranges.values()):
            raise ValueError(f"{step}: unexpected visible text")
        # UNO's XNameAccess need not enumerate in document order. The saved
        # XML must establish that order even for two equal citations.
        if marks != ranges or (ordered and list(marks) != list(ranges)):
            raise ValueError(f"{step}: unexpected reference ranges")
        report(f"PASS {step}")

    with launch(path, False) as host:
        check("B1.empty", host.read())
        for step, plan in enumerate(plans, 1):
            site, value = plan["citations"][-1]
            name = f"scrinium-cite-{site}"
            ranges[name] = value
            host.put(name, value)
            check(f"B1.cite{step}", host.read())

        name = "scrinium-bibliography"
        ranges[name] = "\n".join(text for _, text in plans[-1]["bibliography"])
        for step in ("insert", "update1", "update2"):
            host.put(name, ranges[name])
            check(f"B2.{step}", host.read())
        host.save()

    check("B3.odt", inspect(path), ordered=True)
    with launch(path, True) as host:
        check("B3.reopen", host.read())
