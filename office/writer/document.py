"""Capture and revalidate reference ranges in a plain Writer document."""

import json
import os
import re
from functools import cmp_to_key
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.dom.minidom import parseString
from zipfile import ZipFile

import uno
import unohelper
from com.sun.star.document import XUndoAction

_PROPERTY = "ScriniumBib"
_NAME = re.compile(r"scrinium-(?:cite-[1-9][0-9]*|bibliography)")


def _read(doc):
    properties = doc.DocumentProperties.UserDefinedProperties
    if not properties.PropertySetInfo.hasPropertyByName(_PROPERTY):
        return ""
    data = properties.getPropertyValue(_PROPERTY)
    if not isinstance(data, str) or not data:
        raise ValueError("Invalid Scrinium property")
    return data


def _write(doc, data):
    properties = doc.DocumentProperties.UserDefinedProperties
    if properties.PropertySetInfo.hasPropertyByName(_PROPERTY):
        if data:
            properties.setPropertyValue(_PROPERTY, data)
        else:
            properties.removeProperty(_PROPERTY)
    elif data:
        properties.addProperty(_PROPERTY, 128, data)  # REMOVABLE


class _Metadata(unohelper.Base, XUndoAction):
    """Writer records text edits automatically, but not custom properties."""

    Title = "Scrinium Bib"

    def __init__(self, doc, before, after):
        self.doc = doc
        self.before = before
        self.after = after

    def undo(self):
        _write(self.doc, self.before)

    def redo(self):
        _write(self.doc, self.after)


def _check(data, names):
    if data == "" and not names:
        return
    if not isinstance(data, str) or not isinstance(json.loads(data), dict):
        raise TypeError("Expected Scrinium document state")


def _offset(text, position):
    cursor = text.createTextCursorByRange(position)
    cursor.gotoStart(True)
    return len(cursor.String)


def _value(runs):
    for run in runs:
        text = run.get("text")
        if (
            not isinstance(text, str)
            or re.search(r"[\x00-\x08\x0b-\x1f\ud800-\udfff\ufffe\uffff]", text)
            or any(
                not isinstance(run.get(key), bool)
                for key in ("bold", "italic", "superscript", "subscript")
            )
            or (run["superscript"] and run["subscript"])
        ):
            raise ValueError("Invalid formatted text")
    return "".join(run["text"] for run in runs)


def _format(cursor, run):
    weight = 150.0 if run["bold"] else 100.0
    posture = uno.Enum(
        "com.sun.star.awt.FontSlant", "ITALIC" if run["italic"] else "NONE"
    )
    shift = 33 if run["superscript"] else -33 if run["subscript"] else 0
    cursor.setPropertyValues(
        (
            "CharEscapement",
            "CharEscapementHeight",
            "CharPosture",
            "CharPostureAsian",
            "CharPostureComplex",
            "CharWeight",
            "CharWeightAsian",
            "CharWeightComplex",
        ),
        (
            shift,
            58 if shift else 100,
            posture,
            posture,
            posture,
            weight,
            weight,
            weight,
        ),
    )


def _advance(cursor, count, select=False):
    # XTextCursor.goRight takes a signed short.
    while count:
        step = min(count, 32767)
        if not cursor.goRight(step, select):
            raise ValueError("Unexpected end of text")
        count -= step


def _body(doc):
    text = doc.Text
    body = text.String
    marks = doc.ReferenceMarks
    if marks.Count > 10000:
        raise ValueError("Too many references")
    anchors = []
    for name in marks.ElementNames:
        anchor = marks.getByName(name).Anchor
        if not _NAME.fullmatch(name) or anchor.Text != text or not anchor.String:
            raise ValueError("Unsupported reference mark")
        anchors.append((anchor, name))

    # XTextRangeCompare returns +1 when the left range starts first.
    # Read gaps once instead of copying every prefix for long manuscripts.
    anchors.sort(key=cmp_to_key(lambda a, b: -text.compareRegionStarts(a[0], b[0])))
    cursor = text.createTextCursorByRange(text.Start)
    locations = []
    end = 0
    for anchor, name in anchors:
        if text.compareRegionStarts(cursor, anchor) < 0:
            raise ValueError("Overlapping reference ranges")
        cursor.gotoRange(anchor.Start, True)
        start = end + len(cursor.String)
        value = anchor.String
        end = start + len(value)
        if body[start:end] != value:
            raise ValueError("Invalid reference range")
        locations.append((start, end, name))
        cursor.gotoRange(anchor.End, False)
    return body, locations


def _option(name, value):
    option = uno.createUnoStruct("com.sun.star.beans.PropertyValue")
    option.Name = name
    option.Value = value
    return option


def _strip(xml, kind, targets):
    # Preserve prefixes, which appear in ODF attribute values as well as tags.
    namespace = f"urn:oasis:names:tc:opendocument:xmlns:{kind}:1.0"
    with parseString(xml) as tree:
        for tag, names in targets.items():
            found = []
            for node in tree.getElementsByTagNameNS(namespace, tag):
                name = node.getAttributeNS(namespace, "name")
                if kind == "meta" and name != _PROPERTY:
                    continue
                found.append(name)
                node.parentNode.removeChild(node)
            if found != names:
                raise ValueError("Writer omitted or changed private data")
        return tree.toxml(encoding="utf-8")


def _clean(source, output, names):
    with ZipFile(source) as archive, ZipFile(output, "x") as clean:
        if archive.read("mimetype") != b"application/vnd.oasis.opendocument.text":
            raise ValueError("Not an ODT document")
        transforms = {
            "content.xml": (
                "text",
                {
                    "reference-mark-start": names,
                    "reference-mark-end": names,
                    "reference-mark": [],
                },
            ),
            "meta.xml": ("meta", {"user-defined": [_PROPERTY]}),
        }
        for entry in archive.infolist():
            name = entry.filename
            if name.startswith(("Scripts/", "Basic/", "Dialogs/")):
                raise ValueError("Script libraries are unsupported")
            xml = archive.read(entry)
            if name in transforms:
                xml = _strip(xml, *transforms.pop(name))
            clean.writestr(entry, xml)
        if transforms:
            raise ValueError("Incomplete Writer package")


def capture(doc):
    """Record the document and its insertion point before presenting a dialog."""
    try:
        return _Snapshot(doc)
    except Exception as exc:
        raise ValueError("Unsupported Writer document or selection") from exc


class _Snapshot:
    def __init__(self, doc):
        if (
            not doc.supportsService("com.sun.star.text.TextDocument")
            or doc.isReadonly()
            or doc.RecordChanges
            or doc.Redlines.Count
            or doc.TextSections.Count
            or doc.Footnotes.Count
            or doc.Endnotes.Count
            or doc.TextTables.Count
            or doc.TextFrames.Count
            or doc.GraphicObjects.Count
            or doc.EmbeddedObjects.Count
            or doc.Bookmarks.Count
            or doc.ContentControls.Count
            or doc.DrawPage.Count
            or doc.TextFields.createEnumeration().hasMoreElements()
            or doc.DocumentIndexes.Count
            or doc.UndoManager.isLocked()
        ):
            raise ValueError("Only unprotected plain text documents are supported")
        self.doc = doc
        self.url = doc.URL
        self.history = doc.UndoManager.AllUndoActionTitles
        if self.url and (
            not self.url.lower().endswith(".odt")
            or not any(
                p.Name == "FilterName" and p.Value == "writer8" for p in doc.Args
            )
        ):
            raise ValueError("Use an ODT document")
        self.controller = doc.CurrentController
        view = self.controller.ViewCursor
        if (
            self.controller.Selection.Count != 1
            or view.Text != doc.Text
            or not view.isCollapsed()
        ):
            raise ValueError("Place the caret in the main text")
        self.caret = _offset(doc.Text, view.Start)
        self.body, self.locations = _body(doc)
        self.texts = {name: self.body[start:end] for start, end, name in self.locations}
        self.names = list(self.texts)
        self.selection = next(
            (n for start, end, n in self.locations if start <= self.caret < end), None
        )
        self.index = sum(1 for _, end, _ in self.locations if end <= self.caret)
        self.data = _read(doc)
        _check(self.data, self.names)

    def _validate(self):
        if vars(self) != vars(capture(self.doc)):
            raise ValueError("Writer document or selection changed")

    def export(self, path):
        """Export a new ODT without Scrinium state. Never open the copy in Writer."""
        self._validate()
        target = Path(path)
        if (
            not self.data
            or not target.is_absolute()
            or target.suffix.lower() != ".odt"
            or target.exists()
            or target.is_symlink()
        ):
            raise ValueError("Choose a new ODT file")
        try:
            events = self.doc.Events
            if any(events.getByName(name) for name in events.ElementNames):
                raise ValueError("Script events are unsupported")
            # Do not stage an unredacted ODT in a shared submission directory.
            with (
                TemporaryDirectory() as private,
                TemporaryDirectory(dir=target.parent) as directory,
            ):
                source = Path(private) / "source.odt"
                output = Path(directory) / "clean.odt"
                self.doc.storeToURL(
                    source.as_uri(),
                    (
                        _option("FilterName", "writer8"),
                        _option("Overwrite", False),
                        _option(
                            "MacroExecutionMode",
                            uno.getConstantByName(
                                "com.sun.star.document.MacroExecMode.NEVER_EXECUTE"
                            ),
                        ),
                        _option(
                            "UpdateDocMode",
                            uno.getConstantByName(
                                "com.sun.star.document.UpdateDocMode.NO_UPDATE"
                            ),
                        ),
                    ),
                )
                _clean(source, output, self.names)
                self._validate()
                # Publish atomically without overwriting a concurrently created file.
                os.link(output, target)
        except Exception as exc:
            raise ValueError("Could not create a clean submission copy") from exc

    def apply(self, ranges, data):
        """Replace or remove existing marks and insert at most one at the caret."""
        _check(data, ranges)
        values = {name: _value(runs) for name, runs in ranges.items()}
        for name, value in values.items():
            if not _NAME.fullmatch(name) or not value:
                raise ValueError("Invalid citation range")
        added = [name for name in values if name not in self.texts]
        order = self.names[: self.index] + added + self.names[self.index :]
        if (
            len(added) > 1
            or (added and self.selection)
            or [name for name in order if name in values] != list(values)
        ):
            raise ValueError("Invalid document order or insertion point")
        self._validate()
        doc = self.doc
        undo = doc.UndoManager
        doc.lockControllers()
        started = False
        try:
            undo.enterUndoContext(_Metadata.Title)
            try:
                try:
                    undo.addUndoAction(_Metadata(doc, self.data, data))
                    started = True
                    self._replace(added, values, ranges)
                    _write(doc, data)
                    if _read(doc) != data:
                        raise ValueError("Could not store document state")
                finally:
                    undo.leaveUndoContext()
            except Exception as exc:
                if (
                    started
                    and undo.isUndoPossible()
                    and undo.CurrentUndoActionTitle == _Metadata.Title
                ):
                    undo.undo()
                    undo.clearRedo()
                raise ValueError("Writer update failed") from exc
        finally:
            doc.unlockControllers()

    def _replace(self, added, values, ranges):
        doc = self.doc
        text = doc.Text
        edits = self.locations.copy()
        if added:
            edits.insert(self.index, (self.caret, self.caret, added[0]))
        # Adjacent Writer marks can expand into one another during replacement.
        # Removal also deletes the covered text. Restore all runs before marking.
        marks = doc.ReferenceMarks
        for name in reversed(self.names):
            text.removeTextContent(marks.getByName(name))
        cursor = text.createTextCursorByRange(text.Start)
        previous = 0
        expected = []
        positions = []
        offset = 0
        for start, end, name in edits:
            gap = self.body[previous:start]
            _advance(cursor, len(gap))
            value = values.get(name, "")
            expected.extend((gap, value))
            offset += len(gap)
            if value:
                cursor.String = value
                cursor.collapseToEnd()
                positions.append((offset, offset + len(value), name))
            offset += len(value)
            previous = end
        expected.append(self.body[previous:])
        cursor.gotoStart(False)
        previous = 0
        for start, end, name in positions:
            _advance(cursor, start - previous)
            _advance(cursor, end - start, True)
            style = text.createTextCursorByRange(cursor.Start)
            for run in ranges[name]:
                if run["text"]:
                    _advance(style, len(run["text"]), True)
                    _format(style, run)
                    style.collapseToEnd()
            mark = doc.createInstance("com.sun.star.text.ReferenceMark")
            mark.Name = name
            text.insertTextContent(cursor, mark, True)
            cursor.collapseToEnd()
            previous = end
        body, locations = _body(doc)
        if body != "".join(expected) or locations != positions:
            raise ValueError("Writer changed the citation ranges")
