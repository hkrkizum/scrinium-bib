"""Plan a complete update in memory before asking UNO to touch the document."""

import json
import re

BIB = "scrinium-bibliography"
CITE = "scrinium-cite-"
LIMIT = 8 * 1024 * 1024


def require(ok):
    if not ok:
        raise ValueError("Invalid or stale citation data")


def _bound(value):
    return isinstance(value, str) and re.fullmatch("[a-fA-F0-9]{32}", value)


def _initial():
    return {
        "version": 1,
        "next": 1,
        "sources": {},
        "groups": {},
        "texts": {},
        "library": "",
        "style": "nlm",
    }


class Editor:
    """One captured selection and one proposed change. Never retry writes."""

    def __init__(self, snapshot, backend):
        self.view = snapshot
        self.backend = backend
        require(len(snapshot.data) <= LIMIT)
        state = json.loads(snapshot.data) if snapshot.data else _initial()
        self.state = state
        self.order = list(snapshot.names)
        self.groups = state["groups"]
        self.sources = state["sources"]
        require(state["version"] == 1 and 0 < state["next"] < 2**63)
        require(len(self.order) == len(set(self.order)) and len(self.order) <= 10000)
        require(
            set(self.order) == set(state["texts"]) and state["texts"] == snapshot.texts
        )
        require(set(self.order) - {BIB} == set(self.groups))
        require(bool(self.groups) or not self.order)
        require(_bound(state["library"]) if self.groups else state["library"] == "")
        for name, items in self.groups.items():
            require(re.fullmatch(CITE + "[1-9][0-9]*", name))
            require(int(name[len(CITE) :]) < state["next"])
            require(1 <= len(items) <= 100)
            require(len({item["id"] for item in items}) == len(items))
        require(set(self.sources) == self._used())
        require(all(k == str(s["id"]) for k, s in self.sources.items()))

    def _used(self):
        return {str(item["id"]) for group in self.groups.values() for item in group}

    def _insert(self, name):
        require(self.view.selection is None and 0 <= self.view.index <= len(self.order))
        self.order.insert(self.view.index, name)

    def selected(self):
        items = self.groups.get(self.view.selection)
        require(items)
        return [(self.sources[str(item["id"])], item["page"]) for item in items]

    def cite(self, picks, library, edit=False):
        require(_bound(library) and self.state["library"] in ("", library))
        require(
            1 <= len(picks) <= 100 and len({s["id"] for s, _ in picks}) == len(picks)
        )
        self.state["library"] = library
        if edit:
            name = self.view.selection
            require(name in self.groups)
        else:
            name = CITE + str(self.state["next"])
            self.state["next"] += 1
            self._insert(name)
        items = []
        for source, page in picks:
            key = str(source["id"])
            require(self.sources.setdefault(key, source) == source)
            items.append({"id": source["id"], "page": page.strip()})
        self.groups[name] = items
        self.refresh()

    def delete(self):
        name = self.view.selection
        require(name in self.order)
        self.order.remove(name)
        self.groups.pop(name, None)
        if not self.groups:
            self.order.clear()
            self.state["library"] = ""
            self.state.pop("project", None)
        self.refresh()

    def bibliography(self):
        require(self.groups)
        if BIB not in self.order:
            self._insert(BIB)
        self.refresh()

    def compare(self):
        return self.backend(
            {
                "op": "compare",
                "works": list(self.sources.values()),
                "library": self.state["library"],
            }
        )

    def default_project(self, report):
        return self.state.get("project", report["active"])

    def reconcile(self, project, report):
        require(project is None or project in {p["name"] for p in report["projects"]})
        require(self.compare() == report)
        for source in report["changed"]:
            key = str(source["id"])
            require(key in self.sources)
            self.sources[key] = source
        self.state["project"] = project
        self.refresh()

    def refresh(self):
        for key in self.sources.keys() - self._used():
            del self.sources[key]
        ranges = {}
        if self.groups:
            names = [name for name in self.order if name != BIB]
            result = self.backend(
                {
                    "op": "render",
                    "style": self.state["style"],
                    "sources": list(self.sources.values()),
                    "sites": [
                        {"id": int(name[len(CITE) :]), "items": self.groups[name]}
                        for name in names
                    ],
                }
            )
            require(len(names) == len(result["citations"]))
            outputs = dict(zip(names, result["citations"]))
            outputs[BIB] = result["bibliography"]
            ranges = {name: outputs[name] for name in self.order}
        self.state["texts"] = {
            name: "".join(run["text"] for run in runs) for name, runs in ranges.items()
        }
        require(all(self.state["texts"].values()))
        data = json.dumps(self.state, ensure_ascii=False, separators=(",", ":"))
        require(len(data.encode()) <= LIMIT)
        self.view.apply(ranges, data)
