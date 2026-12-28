"""Run under xvfb-run with PyUNO. Never open a user's profile or library."""

import argparse
import json
import os
import signal
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4

EXTENSION = "org.scrinium.bib.writer"


def wait(description, probe):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        result = probe()
        if result:
            return result
        time.sleep(0.1)
    raise TimeoutError(description)


def children(context):
    for index in range(context.AccessibleChildCount):
        yield context.getAccessibleChild(index).AccessibleContext


def controls(context):
    yield context
    for child in children(context):
        yield from controls(child)


def menu(document):
    import uno

    frame = document.CurrentController.Frame
    role = uno.getConstantByName("com.sun.star.accessibility.AccessibleRole.MENU_BAR")
    bars = children(frame.ContainerWindow.AccessibleContext)
    bar = next(node for node in bars if node.AccessibleRole == role)
    return [node for node in children(bar) if node.AccessibleName == "Scrinium"]


def dialog(toolkit, label=None):
    from com.sun.star.beans import UnknownPropertyException
    from com.sun.star.lang import DisposedException, IndexOutOfBoundsException

    # A popup or a dialog may disappear while we enumerate the top windows.
    for index in range(toolkit.TopWindowCount):
        try:
            window = toolkit.getTopWindow(index)
            if window is not None and window.isVisible():
                context = window.AccessibleContext
                if (
                    context is not None
                    and context.AccessibleName == "Scrinium Bib"
                    and (label is None or matches(context, label))
                ):
                    return context
        except (DisposedException, IndexOutOfBoundsException, UnknownPropertyException):
            continue
    return None


def toolbar(document):
    manager = document.CurrentController.Frame.LayoutManager
    return any(
        element.ResourceURL == "private:resource/toolbar/addon_" + EXTENSION
        for element in manager.getElements()
    )


def invoke(document, command):
    # Activate actual Writer menu items, not a direct call to the Python handler.
    (entry,) = wait("Scrinium menu", lambda: menu(document))
    if not entry.doAccessibleAction(0):
        raise AssertionError("Cannot open Scrinium menu")
    item = next(
        (node for node in children(entry) if node.AccessibleName.startswith(command)),
        None,
    )
    if item is None or not item.doAccessibleAction(0):
        raise AssertionError(f"Cannot activate {command}")


def matches(window, text):
    return [node for node in controls(window) if text in node.AccessibleName]


def open_dialog(document, toolkit, command, expected):
    invoke(document, command)
    return wait(expected, lambda: dialog(toolkit, expected))


def press(window, label):
    item = next(
        (node for node in controls(window) if node.AccessibleName == label), None
    )
    if item is None or not item.doAccessibleAction(0):
        raise AssertionError(f"Cannot activate {label}")


def key(toolkit, name):
    subprocess.run(
        [
            "xdotool",
            "search",
            "--onlyvisible",
            "--name",
            "^Scrinium Bib$",
            "windowfocus",
        ],
        check=True,
        timeout=4,
    )
    subprocess.run(["xdotool", "key", name], check=True, timeout=4)
    wait(f"{name} must dismiss Scrinium Bib", lambda: dialog(toolkit) is None)


def cancel(document, toolkit):
    key(toolkit, "Escape")
    if (
        document.Text.String
        or document.isModified()
        or document.ReferenceMarks.ElementNames
    ):
        raise AssertionError("Cancel changed the document")


def confirm(document, toolkit):
    window = open_dialog(document, toolkit, "Insert Citation", "Alpha")
    press(window, "Add")
    wait("Alpha in citation order", lambda: len(matches(window, "Alpha")) == 2)
    press(window, "OK")
    wait("insert citation", lambda: document.Text.String == "(1)")
    document.Text.insertString(document.Text.End, " \r", False)
    document.CurrentController.ViewCursor.gotoEnd(False)
    invoke(document, "Insert / Refresh Bibliography")
    wait("insert bibliography", lambda: "Alpha" in document.Text.String)
    marks = document.ReferenceMarks
    if (
        set(marks.ElementNames) != {"scrinium-cite-1", "scrinium-bibliography"}
        or marks.getByName("scrinium-cite-1").Anchor.String != "(1)"
        or "Alpha" not in marks.getByName("scrinium-bibliography").Anchor.String
    ):
        raise AssertionError("Wrong citation or bibliography after confirmation")


def select(window, label):
    (item,) = matches(window, label)
    listing = item.AccessibleParent.AccessibleContext
    listing.selectAccessibleChild(item.AccessibleIndexInParent)


def edit(document, toolkit):
    window = open_dialog(document, toolkit, "Citation Style", "APA")
    select(window, "APA")
    press(window, "OK")
    wait("APA citation", lambda: document.Text.String.startswith("(Vale, 2024)"))

    cursor = document.CurrentController.ViewCursor
    cursor.gotoStart(False)
    cursor.goRight(1, False)
    window = open_dialog(document, toolkit, "Edit Citation", "Alpha")
    query, page = (node for node in controls(window) if hasattr(node, "setText"))
    query.setText("Beta")
    press(window, "Search")
    wait("only Beta", lambda: matches(window, "1 / 1"))
    press(window, "Remove")
    wait("remove Alpha", lambda: not matches(window, "Alpha"))
    press(window, "Add")
    wait("add Beta", lambda: len(matches(window, "Beta")) == 2)
    page.setText("12")
    press(window, "Set page")
    wait("page number", lambda: matches(window, "p. 12"))
    press(window, "OK")
    wait(
        "citation with locator",
        lambda: document.Text.String.startswith("(Vale, 2024, p. 12)"),
    )
    bibliography = document.ReferenceMarks.getByName(
        "scrinium-bibliography"
    ).Anchor.String
    if "Alpha" in bibliography or bibliography.count("Beta") != 1:
        raise AssertionError("Citation edit did not replace Alpha with Beta")


def project(document, toolkit):
    def saved_choice():
        properties = document.DocumentProperties.UserDefinedProperties
        data = json.loads(properties.getPropertyValue("ScriniumBib"))
        return data.get("project", "unset")

    name = "Draft Alpha"
    only = "Bibliographic data only"
    window = open_dialog(document, toolkit, "Writing Project", name)
    press(window, "OK")
    report = wait("project comparison", lambda: dialog(toolkit, "Revised records: 0"))
    for detail in ("Project works not cited here: 1", "Outside project: 1", "Beta"):
        if not matches(report, detail):
            raise AssertionError(f"Missing project detail: {detail}")
    press(report, "Yes")
    wait("document project", lambda: saved_choice() == name)

    window = open_dialog(document, toolkit, "Writing Project", only)
    select(window, only)
    press(window, "OK")
    report = wait("library comparison", lambda: dialog(toolkit, "Revised records: 0"))
    if matches(report, "Outside project"):
        raise AssertionError("Library comparison still showed project counts")
    press(report, "Yes")
    wait("library-only choice", lambda: saved_choice() is None)

    # A deliberate opt-out must survive reopening despite the active project.
    window = open_dialog(document, toolkit, "Writing Project", name)
    (item,) = matches(window, only)
    listing = item.AccessibleParent.AccessibleContext
    if not listing.isAccessibleChildSelected(item.AccessibleIndexInParent):
        raise AssertionError("Writer silently restored the active project")
    key(toolkit, "Escape")


def delete(document, toolkit):
    cursor = document.CurrentController.ViewCursor
    cursor.gotoStart(False)
    cursor.goRight(1, False)
    before = document.Text.String
    prompt = "Remove this citation"
    open_dialog(document, toolkit, "Delete Citation", prompt)
    key(toolkit, "Return")
    if document.Text.String != before or len(document.ReferenceMarks.ElementNames) != 2:
        raise AssertionError("Delete must default to No")
    window = open_dialog(document, toolkit, "Delete Citation", prompt)
    press(window, "Yes")
    wait(
        "remove citation and bibliography",
        lambda: not document.ReferenceMarks.ElementNames,
    )
    if document.Text.String != " \n":
        raise AssertionError(
            "Deletion changed text outside the citation and bibliography"
        )


@contextmanager
def writer(profile):
    import uno
    from com.sun.star.lang import DisposedException

    pipe = f"pipe,name=scrinium-{uuid4().hex};urp;StarOffice.ComponentContext"
    local = uno.getComponentContext()
    resolver = local.ServiceManager.createInstanceWithContext(
        "com.sun.star.bridge.UnoUrlResolver", local
    )
    command = [
        "soffice",
        profile,
        "--norestore",
        "--nodefault",
        "--nofirststartwizard",
        "--nologo",
        "--accept=" + pipe,
    ]
    with subprocess.Popen(command, start_new_session=True) as proc:

        def connect():
            if proc.poll() is not None:
                raise RuntimeError("Writer exited during startup")
            try:
                return resolver.resolve("uno:" + pipe)
            except uno.getClass("com.sun.star.connection.NoConnectException"):
                return None

        try:
            remote = wait("Writer startup", connect)
            create = remote.ServiceManager.createInstanceWithContext
            desktop = create("com.sun.star.frame.Desktop", remote)
            toolkit = create("com.sun.star.awt.Toolkit", remote)
            document = desktop.loadComponentFromURL(
                "private:factory/swriter", "_blank", 0, ()
            )
            yield document, toolkit
            document.close(True)
            try:
                if not desktop.terminate():
                    raise RuntimeError("Writer vetoed shutdown")
            except DisposedException:
                # The process can exit before the UNO reply is delivered.
                pass
            if proc.wait(timeout=10):
                raise RuntimeError("Writer shutdown failed")
        finally:
            if proc.poll() is None:
                os.killpg(proc.pid, signal.SIGKILL)


def exercise(root, package, binary):
    profile = "-env:UserInstallation=" + (root / "profile").as_uri()
    library = root / "library.sqlite3"
    executable = root / "scrinium-bib"
    os.environ.update(
        HOME=str(root),
        XDG_CONFIG_HOME=str(root / "config"),
        XDG_CACHE_HOME=str(root / "cache"),
        XDG_DATA_HOME=str(root / "data"),
        XDG_STATE_HOME=str(root / "state"),
        XDG_RUNTIME_DIR=str(root),
        SCRINIUM_CONFIG_DIR=str(root / "scrinium"),
        SCRINIUM_WRITER_BIN=str(executable),
        SCRINIUM_WRITER_LIBRARY=str(library),
        SCRINIUM_WRITER_SAMPLE_PROJECT="1",
        LC_ALL="C.UTF-8",
        LANGUAGE="en_US",
        SAL_USE_VCLPLUGIN="gen",
    )

    def unopkg(*args):
        return subprocess.check_output(
            ["unopkg", profile, *args], timeout=30, text=True
        )

    subprocess.run([binary, "--writer-sample", library], check=True, timeout=12)
    bibliography = library.with_suffix(".json")
    original = bibliography.read_bytes()
    before = library.read_bytes()
    for action in ("install", "update"):
        unopkg("add", "--force", "--suppress-license", package)
        listing = unopkg("list")
        if (
            listing.count("Identifier: " + EXTENSION) != 1
            or "is registered: yes" not in listing
        ):
            raise AssertionError(f"Failed to {action} the Writer extension")
    with writer(profile) as (document, toolkit):
        wait("Scrinium toolbar", lambda: toolbar(document))
        open_dialog(document, toolkit, "Insert Citation", "SCRINIUM_WRITER_BIN")
        cancel(document, toolkit)
        executable.symlink_to(binary)
        open_dialog(document, toolkit, "Insert Citation", "Alpha")
        cancel(document, toolkit)
        if library.read_bytes() != before:
            raise AssertionError("Search or Cancel modified the library")
        confirm(document, toolkit)
        edit(document, toolkit)
        project(document, toolkit)
        delete(document, toolkit)
        if bibliography.read_bytes() != original:
            raise AssertionError("Writer changed the Quarto bibliography")
    unopkg("remove", EXTENSION)
    if EXTENSION in unopkg("list"):
        raise AssertionError("Writer extension still installed")
    with writer(profile) as (document, _):
        if menu(document) or toolbar(document):
            raise AssertionError("Scrinium menu or toolbar survived removal")
    print(
        "Writer install, update, missing host, search, cancel, citation, bibliography, style, edit, project, deletion and removal passed"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("extension", type=Path)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        exercise(
            Path(directory),
            args.extension.resolve(strict=True),
            args.binary.resolve(strict=True),
        )
