"""Native UNO dialogs for the Scrinium commands. Only the local app reads SQLite."""

import os

import uno
import unohelper
from com.sun.star.awt import XActionListener
from com.sun.star.awt.MessageBoxButtons import (
    BUTTONS_OK,
    BUTTONS_YES_NO,
    DEFAULT_BUTTON_NO,
)
from com.sun.star.awt.MessageBoxResults import YES
from com.sun.star.awt.MessageBoxType import ERRORBOX, INFOBOX, QUERYBOX

from .bridge import Failure, call
from .document import capture
from .editor import BIB, Editor

TITLE = "Scrinium Bib"
STYLES = {
    "nlm": "NLM",
    "apa": "APA",
    "ama": "AMA",
    "nature": "Nature",
    "sist02": "SIST 02",
}


def tr(en, ja):
    lang = os.getenv("LANGUAGE") or os.getenv("LC_ALL") or os.getenv("LANG", "")
    return ja if lang.startswith("ja") else en


def error(code):
    binary = tr(
        "Set SCRINIUM_WRITER_BIN to the absolute path of Scrinium Bib, then restart Writer.",
        "SCRINIUM_WRITER_BIN \u306b Scrinium Bib \u306e\u7d76\u5bfe\u30d1\u30b9\u3092\u6307\u5b9a\u3057\uff0cWriter \u3092\u518d\u8d77\u52d5\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
    )
    return {
        "binary": binary,
        "library": tr(
            "Open a library in Scrinium Bib or set SCRINIUM_WRITER_LIBRARY.",
            "Scrinium Bib \u3067\u30e9\u30a4\u30d6\u30e9\u30ea\u3092\u958b\u304f\u304b\uff0cSCRINIUM_WRITER_LIBRARY \u3092\u6307\u5b9a\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
        "hidden-page": tr(
            "This style hides page locators. Choose APA or remove the pages.",
            "\u3053\u306e\u30b9\u30bf\u30a4\u30eb\u3067\u306f\u5f15\u7528\u30da\u30fc\u30b8\u304c\u8868\u793a\u3055\u308c\u307e\u305b\u3093\u3002APA \u306b\u5207\u308a\u66ff\u3048\u308b\u304b\uff0c\u30da\u30fc\u30b8\u6307\u5b9a\u3092\u5916\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
        "changed": tr(
            "The selected records changed. Search again.",
            "\u9078\u629e\u3057\u305f\u6587\u732e\u304c\u5909\u66f4\u3055\u308c\u307e\u3057\u305f\u3002\u518d\u691c\u7d22\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
        "foreign": tr(
            "Open the original library for this document.",
            "\u3053\u306e\u6587\u66f8\u306e\u5143\u306e\u30e9\u30a4\u30d6\u30e9\u30ea\u3092\u958b\u3044\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
        "missing": tr(
            "A cited record is missing. The document retains its saved bibliography.",
            "\u30e9\u30a4\u30d6\u30e9\u30ea\u306b\u898b\u3064\u304b\u3089\u306a\u3044\u6587\u732e\u304c\u3042\u308a\u307e\u3059\u3002\u6587\u66f8\u306b\u4fdd\u5b58\u3055\u308c\u305f\u66f8\u8a8c\u306f\u7dad\u6301\u3055\u308c\u307e\u3059\u3002",
        ),
        "caret": tr(
            "Place the caret inside a citation or bibliography.",
            "\u5f15\u7528\u307e\u305f\u306f\u6587\u732e\u4e00\u89a7\u306e\u4e2d\u306b\u30ab\u30fc\u30bd\u30eb\u3092\u7f6e\u3044\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
        "empty": tr(
            "Insert a citation first.",
            "\u5148\u306b\u5f15\u7528\u3092\u633f\u5165\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
        "outside": tr(
            "Move the caret outside the citation.",
            "\u5f15\u7528\u306e\u5916\u306b\u30ab\u30fc\u30bd\u30eb\u3092\u79fb\u52d5\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
        "format": tr(
            "Unable to format these records with the selected style.",
            "\u6307\u5b9a\u3057\u305f\u30b9\u30bf\u30a4\u30eb\u3067\u306f\u6574\u5f62\u3067\u304d\u307e\u305b\u3093\u3002",
        ),
    }.get(
        code,
        tr(
            "Check the document and caret. Use a writable ODT with plain paragraphs, no selection or tracked changes, and intact citation ranges. Check the result before retrying.",
            "\u6587\u66f8\u3068\u30ab\u30fc\u30bd\u30eb\u4f4d\u7f6e\u3092\u78ba\u8a8d\u3057\u3066\u304f\u3060\u3055\u3044\u3002\u9078\u629e\u7bc4\u56f2\u3084\u5909\u66f4\u5c65\u6b74\u306e\u306a\u3044\uff0c\u7de8\u96c6\u53ef\u80fd\u306a\u901a\u5e38\u306e\u6bb5\u843d\u3060\u3051\u306e ODT \u304c\u5bfe\u8c61\u3067\u3059\u3002\u5f15\u7528\u7bc4\u56f2\u3068\u51e6\u7406\u7d50\u679c\u3092\u78ba\u8a8d\u3057\u3066\u304b\u3089\u518d\u5b9f\u884c\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
        ),
    )


class Action(unohelper.Base, XActionListener):
    def __init__(self, fn):
        self.fn = fn

    def actionPerformed(self, event):
        self.fn()

    def disposing(self, event):
        pass


class Dialog:
    def __init__(self, owner, width, height):
        self.owner = owner
        self.model = owner.service("awt.UnoControlDialogModel")
        self.model.Title = TITLE
        self.model.Width = width
        self.model.Height = height
        self.ctrl = owner.service("awt.UnoControlDialog")
        self.callbacks = {}

    def add(self, name, kind, x, y, w, h, label=None, **kwargs):
        model = self.model.createInstance(
            "com.sun.star.awt.UnoControl" + kind + "Model"
        )
        model.Name = name
        model.PositionX = x
        model.PositionY = y
        model.Width = w
        model.Height = h
        model.TabIndex = len(self.model.getElementNames())
        if label is not None:
            model.Label = label
        for key, value in kwargs.items():
            setattr(model, key, value)
        self.model.insertByName(name, model)

    def button(self, name, label, x, y, w, callback=None, kind=0):
        self.add(name, "Button", x, y, w, 16, label, PushButtonType=kind)
        if callback:
            self.callbacks[name] = callback

    def controls(self, x, y):
        self.button("ok", "OK", x, y, 52, kind=1)
        self.button(
            "cancel",
            tr("Cancel", "\u30ad\u30e3\u30f3\u30bb\u30eb"),
            x + 56,
            y,
            62,
            kind=2,
        )

    def get(self, name):
        return self.ctrl.getControl(name)

    def open(self):
        self.ctrl.setModel(self.model)
        for name, callback in self.callbacks.items():
            self.get(name).addActionListener(Action(callback))
        self.ctrl.createPeer(self.owner.toolkit, self.owner.frame.ContainerWindow)

    def choose(self, name):
        index = self.get(name).getSelectedItemPos()
        return index if index >= 0 else None

    def items(self, name, rows, index=0):
        field = self.get(name)
        field.removeItems(0, field.getItemCount())
        if rows:
            field.addItems(tuple(rows), 0)
            field.selectItemPos(min(len(rows) - 1, index), True)


def describe(work):
    family = ", ".join(author[0] for author in work["authors"][:2])
    return f"{family} ({work['year'] or '-'})   {work['title']}   [{work['key']}]"


class Picker(Dialog):
    def __init__(self, owner, editor, edit):
        super().__init__(owner, 355, 265)
        self.editor = editor
        self.edit = edit
        self.group = editor.selected() if edit else []
        self.token = None
        self.add(
            "prompt",
            "FixedText",
            8,
            6,
            339,
            11,
            tr(
                "Search by author, year, title, key or DOI",
                "\u8457\u8005\uff0c\u5e74\uff0c\u8868\u984c\uff0c\u5f15\u7528\u30ad\u30fc\uff0cDOI \u3067\u691c\u7d22",
            ),
        )
        self.add("query", "Edit", 8, 19, 277, 16)
        self.button("search", tr("Search", "\u691c\u7d22"), 290, 19, 57, self.search)
        self.add("results", "ListBox", 8, 39, 339, 61)
        self.add("count", "FixedText", 8, 104, 210, 12)
        self.button("add", tr("Add", "\u8ffd\u52a0"), 290, 103, 57, self.append)
        self.add(
            "heading",
            "FixedText",
            8,
            120,
            339,
            12,
            tr(
                "Citation order and page numbers",
                "\u5f15\u7528\u9806\u3068\u30da\u30fc\u30b8",
            ),
        )
        self.add("chosen", "ListBox", 8, 133, 339, 59)
        self.button("up", tr("Up", "\u4e0a\u3078"), 8, 196, 36, lambda: self.move(-1))
        self.button(
            "down", tr("Down", "\u4e0b\u3078"), 47, 196, 36, lambda: self.move(1)
        )
        self.button("remove", tr("Remove", "\u9664\u5916"), 86, 196, 50, self.remove)
        self.add("page", "Edit", 145, 196, 89, 16)
        self.button(
            "set",
            tr("Set page", "\u30da\u30fc\u30b8\u6307\u5b9a"),
            237,
            196,
            55,
            self.locate,
        )
        self.button(
            "clear",
            tr("Clear", "\u89e3\u9664"),
            295,
            196,
            52,
            lambda: self.locate(True),
        )
        self.add(
            "hint",
            "FixedText",
            8,
            217,
            339,
            13,
            tr(
                "Each reference can appear once in this group. Page numbers require a compatible style.",
                "1 \u30b0\u30eb\u30fc\u30d7\u5185\u306f\u540c\u4e00\u6587\u732e 1 \u4ef6\u307e\u3067\u3002\u30da\u30fc\u30b8\u6307\u5b9a\u306b\u306f APA \u306a\u3069\u306e\u5bfe\u5fdc\u30b9\u30bf\u30a4\u30eb\u3092\u4f7f\u7528\u3057\u307e\u3059\u3002",
            ),
        )
        self.controls(229, 240)

    def update(self, i=0):
        rows = [(f"p. {p}   " if p else "") + describe(w) for w, p in self.group]
        self.items("chosen", rows, i)
        self.get("ok").setEnable(bool(rows))

    def search(self):
        try:
            result = call({"op": "search", "query": self.get("query").Text})
            if self.token and self.token != result["token"]:
                raise Failure("changed")
            self.token = result["token"]
            self.works = result["works"]
            self.items("results", [describe(w) for w in self.works])
            self.get("count").Text = f"{len(self.works)} / {result['total']}"
        except Failure as exc:
            if not self.token:
                raise
            self.owner.message(error(str(exc)), ERRORBOX)

    def append(self):
        i = self.choose("results")
        if i is None:
            return
        work = self.works[i]
        for index, (w, _) in enumerate(self.group):
            if w["id"] == work["id"]:
                self.update(index)
                return
        self.group.append((work, ""))
        self.update(len(self.group) - 1)

    def move(self, delta):
        i = self.choose("chosen")
        if i is not None and 0 <= i + delta < len(self.group):
            self.group.insert(i + delta, self.group.pop(i))
            self.update(i + delta)

    def remove(self):
        i = self.choose("chosen")
        if i is not None:
            self.group.pop(i)
            self.update(i)

    def locate(self, clear=False):
        i = self.choose("chosen")
        if i is not None:
            self.group[i] = (
                self.group[i][0],
                "" if clear else self.get("page").Text.strip(),
            )
            self.get("page").Text = ""
            self.update(i)

    def show(self):
        try:
            self.open()
            self.search()
            self.update()
            self.get("query").setFocus()
            if self.ctrl.execute() != 1 or not self.group:
                return
        finally:
            self.ctrl.dispose()
        verified = call(
            {
                "op": "verify",
                "token": self.token,
                "library": self.editor.state["library"],
                "works": [w for w, _ in self.group],
            }
        )
        self.editor.cite(self.group, verified["library"], self.edit)


class Window:
    def __init__(self, ctx, frame):
        self.ctx = ctx
        self.frame = frame
        self.toolkit = self.service("awt.Toolkit")

    def service(self, name):
        return self.ctx.ServiceManager.createInstanceWithContext(
            "com.sun.star." + name, self.ctx
        )

    def message(self, text, kind=INFOBOX):
        # YES_NO with NO as the explicit default.
        box = self.toolkit.createMessageBox(
            self.frame.ContainerWindow,
            kind,
            BUTTONS_YES_NO | DEFAULT_BUTTON_NO if kind == QUERYBOX else BUTTONS_OK,
            TITLE,
            text,
        )
        try:
            return box.execute() == YES
        finally:
            box.dispose()

    def choose(self, text, options, current):
        dialog = Dialog(self, 274, 163)
        dialog.add("label", "FixedText", 8, 8, 258, 35, text, MultiLine=True)
        dialog.add("options", "ListBox", 8, 46, 258, 83)
        dialog.controls(148, 138)
        try:
            dialog.open()
            dialog.items(
                "options", list(options.values()), list(options).index(current)
            )
            if dialog.ctrl.execute() == 1:
                i = dialog.choose("options")
                if i is not None:
                    return list(options)[i]
            return None
        finally:
            dialog.ctrl.dispose()

    def perform(self, command):
        page = capture(self.frame.Controller.Model)
        editor = Editor(page, call)
        if command == "insert" and page.selection:
            raise Failure("outside")
        if command == "edit" and page.selection not in editor.groups:
            raise Failure("caret")
        if command in ("edit", "insert"):
            Picker(self, editor, command == "edit").show()
        elif command == "style":
            style = self.choose(
                tr(
                    "Choose a citation style for this document.",
                    "\u6587\u66f8\u5168\u4f53\u306b\u4f7f\u7528\u3059\u308b\u5f15\u7528\u30b9\u30bf\u30a4\u30eb\u3092\u9078\u629e\u3057\u3066\u304f\u3060\u3055\u3044\u3002",
                ),
                STYLES,
                editor.state["style"],
            )
            if style:
                editor.state["style"] = style
                editor.refresh()
        elif not editor.groups:
            raise Failure("empty")
        elif command == "delete":
            if not page.selection:
                raise Failure("caret")
            prompt = (
                tr(
                    "Remove this bibliography?",
                    "\u3053\u306e\u6587\u732e\u4e00\u89a7\u3092\u524a\u9664\u3057\u307e\u3059\u304b\u3002",
                )
                if page.selection == BIB
                else tr(
                    "Remove this citation and update the bibliography?",
                    "\u3053\u306e\u5f15\u7528\u3092\u524a\u9664\u3057\u3066\u6587\u732e\u4e00\u89a7\u3092\u66f4\u65b0\u3057\u307e\u3059\u304b\u3002",
                )
            )
            if self.message(prompt, QUERYBOX):
                editor.delete()
        elif command == "bibliography":
            editor.bibliography()
        elif command == "refresh":
            editor.refresh()
        elif command == "export":
            self.export(page)
        elif command == "project":
            self.project(editor)

    def project(self, editor):
        report = editor.compare()
        projects = {p["name"]: p for p in report["projects"]}
        options = {
            "": tr("Bibliographic data only", "\u66f8\u8a8c\u60c5\u5831\u306e\u307f")
        }
        options.update(
            {
                key: f"{key}   ({p['matched']}/{len(editor.sources)})"
                for key, p in projects.items()
            }
        )
        selected = editor.state.get("project") or report["active"]
        project = self.choose(
            tr(
                "Compare with a writing project. Counts show cited works in the project. Quarto files are unchanged.",
                "\u57f7\u7b46\u30d7\u30ed\u30b8\u30a7\u30af\u30c8\u3092\u9078\u629e\u3057\u3066\u304f\u3060\u3055\u3044\u3002\u62ec\u5f27\u5185\u306f\u4e00\u81f4\u4ef6\u6570\u3068\u5f15\u7528\u6587\u732e\u6570\u3067\u3059\u3002Quarto \u306e\u30d5\u30a1\u30a4\u30eb\u306f\u5909\u66f4\u3057\u307e\u305b\u3093\u3002",
            ),
            options,
            selected if selected in options else "",
        )
        if project is None:
            return
        lines = []

        def labels(ids):
            names = [editor.sources[str(key)]["key"] for key in ids[:8]]
            return ", ".join(names) + (" ..." if len(ids) > 8 else "")

        if project:
            row = projects[project]
            lines.append(project)
            lines.append(
                tr(
                    "Project works not cited here",
                    "\u3053\u306e\u539f\u7a3f\u3067\u672a\u5f15\u7528",
                )
                + f": {row['unused']}"
            )
            lines.append(
                tr("Outside project", "\u30d7\u30ed\u30b8\u30a7\u30af\u30c8\u5916")
                + f": {len(row['outside'])}  "
                + labels(row["outside"])
            )
        lines.append(
            tr(
                "Missing from library (keep saved records)",
                "\u30e9\u30a4\u30d6\u30e9\u30ea\u306b\u306a\u3044\u6587\u732e\uff08\u4fdd\u5b58\u6e08\u307f\u306e\u60c5\u5831\u3092\u7dad\u6301\uff09",
            )
            + f": {len(report['missing'])}  "
            + labels(report["missing"])
        )
        lines.append(
            tr("Revised records", "\u66f8\u8a8c\u5909\u66f4")
            + f": {len(report['changed'])}  "
            + labels([work["id"] for work in report["changed"]])
        )
        lines.append(
            tr(
                "Save this choice and update the document from the library?",
                "\u3053\u306e\u9078\u629e\u3092\u4fdd\u5b58\u3057\uff0c\u5909\u66f4\u3055\u308c\u305f\u66f8\u8a8c\u3092\u539f\u7a3f\u306b\u53cd\u6620\u3057\u307e\u3059\u304b\u3002",
            )
        )
        if self.message("\n".join(lines), QUERYBOX):
            editor.reconcile(project or None, report)

    def export(self, page):
        picker = self.service("ui.dialogs.FilePicker")
        try:
            uno.invoke(picker, "initialize", ((uno.Any("short", 1),),))
            picker.appendFilter("OpenDocument Text", "*.odt")
            picker.setDefaultName("submission.odt")
            if picker.execute() != 1:
                return
            destination = uno.fileUrlToSystemPath(picker.getFiles()[0])
        finally:
            picker.dispose()
        page.export(
            destination
            if destination.lower().endswith(".odt")
            else destination + ".odt"
        )
        self.message(
            tr(
                "Saved a copy without Scrinium links. Other metadata is retained.",
                "Scrinium \u306e\u30ea\u30f3\u30af\u3092\u5916\u3057\u305f\u8907\u88fd\u3092\u4fdd\u5b58\u3057\u307e\u3057\u305f\u3002\u305d\u306e\u4ed6\u306e\u6587\u66f8\u60c5\u5831\u306f\u6b8b\u308a\u307e\u3059\u3002",
            )
        )


def execute(ctx, frame, command):
    window = Window(ctx, frame)
    try:
        window.perform(command)
    except Failure as exc:
        window.message(error(str(exc)), ERRORBOX)
    except Exception:  # noqa: BLE001 - UNO dispatch must contain host errors
        # Never echo local paths or document data into the Writer error dialog.
        window.message(error("document"), ERRORBOX)
