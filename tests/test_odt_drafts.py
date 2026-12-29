"""ODT fixtures for the standalone app. No Writer installation is needed."""

import struct
import subprocess
from io import BytesIO
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

ODF = "urn:oasis:names:tc:opendocument:xmlns:"
MIME = "application/vnd.oasis.opendocument.text"


def odt(last="Alpha"):
    body = f"""<office:document-content xmlns:office="{ODF}office:1.0"
      xmlns:text="{ODF}text:1.0" xmlns:style="{ODF}style:1.0"
      xmlns:fo="{ODF}xsl-fo-compatible:1.0" office:version="1.3">
      <office:automatic-styles><style:style style:family="text" style:name="T1">
      <style:text-properties fo:font-style="italic"/></style:style></office:automatic-styles>
      <office:body><office:text>
      <text:p>&#21407;&#31295; &amp; form</text:p>
      <text:p>First [@Al<text:span text:style-name="T1">pha]</text:span> end</text:p>
      <text:p>Second [@Beta]</text:p>
      <text:p>Repeat [@{last}]</text:p>
      </office:text></office:body></office:document-content>"""
    manifest = f"""<manifest:manifest xmlns:manifest="{ODF}manifest:1.0" manifest:version="1.3">
      <manifest:file-entry manifest:full-path="/" manifest:media-type="{MIME}"/>
      <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
      </manifest:manifest>"""
    data = BytesIO()
    with ZipFile(data, "w", ZIP_DEFLATED) as archive:
        archive.writestr("mimetype", MIME, compress_type=ZIP_STORED)
        archive.writestr("META-INF/manifest.xml", manifest)
        archive.writestr("content.xml", body)
    return data.getvalue()


def check_odt_worker(binary):
    """A real ODT page with a searchable split marker, and PDF from the same input."""
    data = odt()

    def render(mode, source):
        return subprocess.run(
            [binary, "--docx-page-worker", mode],
            input=source,
            capture_output=True,
            timeout=45,
            check=True,
        ).stdout

    frame = struct.pack("<I", len(data)) + data + struct.pack("<I", 0)
    stream = BytesIO(render("stream", frame))
    (length,) = struct.unpack("<I", stream.read(4))
    atlas = stream.read(length)
    if b"First [@Alpha] end" not in atlas:
        raise AssertionError("Missing ODT text or split citation")
    count, width, height, _ = struct.unpack("<IIIf", stream.read(16))
    raster = stream.read()
    if count != 1 or len(raster) != width * height * 4 or min(raster) >= 160:
        raise AssertionError("Invalid or blank ODT page")
    if not render("pdf", data).startswith(b"%PDF-"):
        raise AssertionError("Missing ODT PDF")
    print("ODT page, split marker and PDF rendering passed")
