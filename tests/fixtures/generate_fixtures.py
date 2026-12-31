#!/usr/bin/env python3
"""Generate the synthetic test PDFs in this directory.

Every fixture is built from scratch with the Python standard library only.
No real document is copied, and the metadata carries no personal or company
information: the only values written are a generic title and the name of
this generator. Dates, document IDs, and author names are omitted.

The one exception is encrypted-empty-user-password.pdf, which needs an
encryption writer; it is produced with qpdf when qpdf is available and
skipped with a warning otherwise.

Usage: python3 generate_fixtures.py [output-directory]
"""

import base64
import math
import shutil
import subprocess
import sys
import zlib
from pathlib import Path


class Pdf:
    """Minimal PDF writer: numbered objects, plain xref table."""

    def __init__(self):
        self.objects = []  # list of bytes, object number = index + 1

    def add(self, body):
        if isinstance(body, str):
            body = body.encode("latin-1")
        self.objects.append(body)
        return len(self.objects)

    def stream(self, dict_entries, data, compress=True):
        if isinstance(data, str):
            data = data.encode("latin-1")
        if compress:
            data = zlib.compress(data, 6)
            dict_entries = (dict_entries + " /Filter /FlateDecode").strip()
        header = f"<< {dict_entries} /Length {len(data)} >>".encode("latin-1")
        return self.add(header + b"\nstream\n" + data + b"\nendstream")

    def build(self, root_id, info_id=None):
        out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
        offsets = []
        for number, body in enumerate(self.objects, start=1):
            offsets.append(len(out))
            out += f"{number} 0 obj\n".encode() + body + b"\nendobj\n"
        xref = len(out)
        count = len(self.objects) + 1
        out += f"xref\n0 {count}\n".encode()
        out += b"0000000000 65535 f \n"
        for offset in offsets:
            out += f"{offset:010d} 00000 n \n".encode()
        trailer = f"<< /Size {count} /Root {root_id} 0 R"
        if info_id is not None:
            trailer += f" /Info {info_id} 0 R"
        trailer += " >>"
        out += f"trailer\n{trailer}\nstartxref\n{xref}\n%%EOF\n".encode()
        return bytes(out)


def info(pdf, title):
    return pdf.add(
        f"<< /Title ({title}) /Creator (gyuttopdf test fixture generator) >>"
    )


def font(pdf, base="Helvetica"):
    return pdf.add(
        f"<< /Type /Font /Subtype /Type1 /BaseFont /{base} "
        f"/Encoding /WinAnsiEncoding >>"
    )


def text_lines(lines, x=56, y=760, size=11, leading=15, font_name="F1"):
    ops = [f"BT /{font_name} {size} Tf {leading} TL {x} {y} Td"]
    for index, line in enumerate(lines):
        if index:
            ops.append("T*")
        escaped = line.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
        ops.append(f"({escaped}) Tj")
    ops.append("ET")
    return "\n".join(ops)


LOREM = [
    "This fixture imitates the shape of a real document without copying one.",
    "All text, numbers, and images in this file were generated for testing.",
    "Compression tools should keep this text extractable and unchanged.",
    "Repeated lines give the content stream something realistic to shorten.",
]


def simple_document(
    title,
    pages_content,
    extra_resources="",
    catalog_extra="",
    page_extra="",
    pages_extra="",
):
    """pages_content: list of content-stream strings (uncompressed)."""
    pdf = Pdf()
    f1 = font(pdf)
    f2 = font(pdf, "Courier")
    page_ids = []
    for content in pages_content:
        stream = pdf.stream("", content)
        page_ids.append(
            pdf.add(
                "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
                f"/Contents {stream} 0 R {page_extra} "
                f"/Resources << /Font << /F1 {f1} 0 R /F2 {f2} 0 R >> "
                f"/ProcSet [/PDF /Text] {extra_resources} >> >>"
            )
        )
    kids = " ".join(f"{p} 0 R" for p in page_ids)
    pages = pdf.add(
        f"<< /Type /Pages /Kids [{kids}] /Count {len(page_ids)} {pages_extra} >>"
    )
    # Patch the parent reference now that the Pages object number is known.
    for page_id in page_ids:
        pdf.objects[page_id - 1] = pdf.objects[page_id - 1].replace(
            b"{pages}", str(pages).encode()
        )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R {catalog_extra} >>")
    return pdf.build(catalog, info(pdf, title))


def rgb_image(pdf, width, height, painter):
    raw = bytearray()
    for y in range(height):
        for x in range(width):
            raw += bytes(painter(x, y))
    return pdf.stream(
        f"/Type /XObject /Subtype /Image /Width {width} /Height {height} "
        f"/ColorSpace /DeviceRGB /BitsPerComponent 8",
        bytes(raw),
    )


def business_document():
    lines = ["Quarterly operations report (synthetic)"] + LOREM * 4
    table = []
    for row in range(8):
        y = 420 - row * 22
        table.append(f"0.5 w 56 {y} m 539 {y} l S")
        table.append(
            text_lines(
                [f"Item {row + 1}", f"{(row + 1) * 1234} units"], x=64, y=y + 6, size=10
            )
        )
    content = text_lines(lines) + "\n" + "\n".join(table)
    return simple_document("Synthetic business document", [content])


def lecture_slides():
    pdf = Pdf()
    f1 = font(pdf)
    image = rgb_image(pdf, 240, 135, lambda x, y: (x * 255 // 240, y * 255 // 135, 160))
    content = (
        "0.12 0.2 0.45 rg 0 0 960 540 re f\n"
        "1 1 1 rg\n"
        + text_lines(
            [
                "Lecture slide (synthetic)",
                "- First point",
                "- Second point",
                "- Third point",
            ],
            x=60,
            y=470,
            size=28,
            leading=42,
        )
        + "\nq 420 0 0 236 480 60 cm /Im1 Do Q\n"
    )
    stream = pdf.stream("", content)
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 960 540] "
        f"/Contents {stream} 0 R /Resources << /Font << /F1 {f1} 0 R >> "
        f"/XObject << /Im1 {image} 0 R >> /ProcSet [/PDF /Text /ImageC] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic lecture slides"))


def manual():
    pages = []
    for chapter in range(1, 5):
        pages.append(
            text_lines([f"Chapter {chapter}: operation (synthetic)"] + LOREM * 6)
        )
    return simple_document("Synthetic manual", pages)


def specification():
    pages = []
    for section in range(1, 13):
        pages.append(
            text_lines([f"{section}. Requirements (synthetic)"] + LOREM * 8, size=10)
        )
    return simple_document("Synthetic specification", pages)


def latex_paper():
    # Two-column layout with Type1 fonts and many small form-like rules,
    # imitating the shape of a LaTeX-produced paper.
    left = text_lines(["Abstract (synthetic)"] + LOREM * 3, x=56, y=740, size=9)
    right = text_lines(["1 Introduction"] + LOREM * 3, x=320, y=740, size=9)
    rules = "\n".join(
        f"0.4 w 56 {700 - i * 18} m 280 {700 - i * 18} l S" for i in range(20)
    )
    return simple_document("Synthetic paper", [left + "\n" + right + "\n" + rules])


def print_to_pdf():
    # Direct (inline) font descriptor dictionaries, as produced by some
    # print-to-PDF drivers.
    pdf = Pdf()
    content = text_lines(["Printed page (synthetic)"] + LOREM * 3)
    stream = pdf.stream("", content)
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Resources << /Font << /F1 << "
        "/Type /Font /Subtype /Type1 /BaseFont /Helvetica "
        "/Encoding /WinAnsiEncoding "
        "/FontDescriptor << /Type /FontDescriptor /FontName /Helvetica "
        "/Flags 32 /FontBBox [-166 -225 1000 931] /Ascent 718 /Descent -207 "
        "/CapHeight 718 /StemV 88 >> >> >> /ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic print-to-PDF output"))


def scanned_document():
    width, height = 850, 1100
    raw = bytearray()
    row_bytes = (width + 7) // 8
    for y in range(height):
        row = bytearray([0xFF] * row_bytes)
        if 80 < y < height - 80 and y % 28 < 10:
            for x in range(70, width - 70):
                if (x // 9 + y // 28) % 3:
                    row[x // 8] &= ~(0x80 >> (x % 8))
        raw += row
    pdf = Pdf()
    image = pdf.stream(
        f"/Type /XObject /Subtype /Image /Width {width} /Height {height} "
        f"/ColorSpace /DeviceGray /BitsPerComponent 1",
        bytes(raw),
    )
    stream = pdf.stream("", "q 595 0 0 842 0 0 cm /Im1 Do Q")
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Resources << /XObject << /Im1 {image} 0 R >> "
        "/ProcSet [/PDF /ImageB] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic scanned document"))


def photo_image():
    pdf = Pdf()
    image = rgb_image(
        pdf,
        480,
        300,
        lambda x, y: (
            int(127 + 120 * math.sin(x / 37.0) * math.cos(y / 53.0)),
            int(127 + 120 * math.sin((x + y) / 71.0)),
            int(127 + 120 * math.cos(x / 29.0)),
        ),
    )
    stream = pdf.stream("", "q 500 0 0 328 48 250 cm /Im1 Do Q")
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Resources << /XObject << /Im1 {image} 0 R >> "
        "/ProcSet [/PDF /ImageC] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic photo page"))


def form_fields():
    pdf = Pdf()
    f1 = font(pdf)
    content = text_lines(["Application form (synthetic)", "Name:", "Note:"])
    stream = pdf.stream("", content)
    # Widget with an appearance stream.
    appearance = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 220 20] "
        f"/Resources << /Font << /F1 {f1} 0 R >> >>",
        "BT /F1 11 Tf 2 6 Td (filled value) Tj ET",
    )
    widget1 = pdf.add(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (filled value) "
        "/Rect [120 720 340 740] /F 4 /DA (/F1 11 Tf 0 g) "
        f"/AP << /N {appearance} 0 R >> >>"
    )
    # Widget without an appearance stream; flattening must keep its value.
    widget2 = pdf.add(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (note) /V (keep this value) "
        "/Rect [120 680 340 700] /F 4 /DA (/F1 11 Tf 0 g) >>"
    )
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Annots [{widget1} 0 R {widget2} 0 R] "
        f"/Resources << /Font << /F1 {f1} 0 R >> /ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(
        f"<< /Type /Catalog /Pages {pages} 0 R /AcroForm << "
        f"/Fields [{widget1} 0 R {widget2} 0 R] "
        f"/DR << /Font << /F1 {f1} 0 R >> >> /DA (/F1 11 Tf 0 g) >> >>"
    )
    return pdf.build(catalog, info(pdf, "Synthetic form"))


def annotations():
    pdf = Pdf()
    f1 = font(pdf)
    f2 = font(pdf, "Courier")
    # Appearance stream without Resources: it inherits the page resources
    # and is the only user of /F2.
    appearance = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 120 30]",
        "BT /F2 10 Tf 2 12 Td (annotation note) Tj ET",
    )
    annot = pdf.add(
        "<< /Type /Annot /Subtype /Text /Rect [400 700 520 730] "
        f"/Contents (Synthetic annotation) /AP << /N {appearance} 0 R >> >>"
    )
    stream = pdf.stream("", text_lines(["Annotated page (synthetic)"] + LOREM))
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Annots [{annot} 0 R] "
        f"/Resources << /Font << /F1 {f1} 0 R /F2 {f2} 0 R >> "
        "/ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic annotated page"))


def structured():
    pdf = Pdf()
    f1 = font(pdf)
    # Form XObject carrying marked content with an MCID.
    form = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 300 60] /StructParents 0 "
        f"/Resources << /Font << /F1 {f1} 0 R >> >>",
        "/P <</MCID 0>> BDC BT /F1 12 Tf 4 24 Td (structured form text) Tj ET EMC",
    )
    content = (
        "/P <</MCID 0>> BDC\n"
        + text_lines(["Structured page (synthetic)"])
        + "\nEMC\nq 1 0 0 1 56 640 cm /Fm1 Do Q\n"
    )
    stream = pdf.stream("", content)
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /StructParents 1 "
        f"/Resources << /Font << /F1 {f1} 0 R >> /XObject << /Fm1 {form} 0 R >> "
        "/ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    elem = pdf.add(
        "<< /Type /StructElem /S /P /Pg {page} 0 R /K 0 >>".replace("{page}", str(page))
    )
    root = pdf.add(
        f"<< /Type /StructTreeRoot /K [{elem} 0 R] "
        f"/ParentTree << /Nums [0 [{elem} 0 R] 1 [{elem} 0 R]] >> >>"
    )
    catalog = pdf.add(
        f"<< /Type /Catalog /Pages {pages} 0 R /StructTreeRoot {root} 0 R "
        "/MarkInfo << /Marked true >> /Lang (en) >>"
    )
    return pdf.build(catalog, info(pdf, "Synthetic structured page"))


def signed():
    pdf = Pdf()
    f1 = font(pdf)
    stream = pdf.stream("", text_lines(["Signed page (synthetic)"] + LOREM))
    signature = pdf.add(
        "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached "
        "/ByteRange [0 0 0 0] /Contents <00000000000000000000000000000000> >>"
    )
    widget = pdf.add(
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (signature) "
        f"/V {signature} 0 R /Rect [56 640 256 690] /F 4 >>"
    )
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Annots [{widget} 0 R] "
        f"/Resources << /Font << /F1 {f1} 0 R >> /ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(
        f"<< /Type /Catalog /Pages {pages} 0 R /AcroForm << "
        f"/Fields [{widget} 0 R] /SigFlags 3 >> >>"
    )
    return pdf.build(catalog, info(pdf, "Synthetic signed page"))


def regression_small_cm():
    content = (
        text_lines(["Small transform (synthetic)"])
        + "\nq 0.00004 0 0 0.00004 100 100 cm 0 0 10000 10000 re f Q\n"
    )
    return simple_document("Synthetic small cm", [content])


def regression_rotate_zero():
    content = text_lines(["Upright page (synthetic)"] + LOREM)
    return simple_document(
        "Synthetic rotate zero",
        [content],
        page_extra="/Rotate 0",
        pages_extra="/Rotate 90",
    )


def regression_named_colorspace_image():
    pdf = Pdf()
    cs = pdf.add("[/ICCBased << /N 3 /Alternate /DeviceRGB >>]")
    # The ICC stream reference above is a placeholder dict; use a plain
    # calibrated space instead so the file stays self-contained.
    pdf.objects[cs - 1] = (
        b"[/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [2.2 2.2 2.2] >>]"
    )
    raw = bytes([200, 40, 40] * 64 * 64)
    image = pdf.stream(
        "/Type /XObject /Subtype /Image /Width 64 /Height 64 "
        "/ColorSpace /CS1 /BitsPerComponent 8",
        raw,
    )
    stream = pdf.stream("", "q 200 0 0 200 56 560 cm /Im1 Do Q")
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Resources << /XObject << /Im1 {image} 0 R >> "
        f"/ColorSpace << /CS1 {cs} 0 R >> /ProcSet [/PDF /ImageC] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic named color space image"))


def regression_pattern_content():
    pdf = Pdf()
    f1 = font(pdf)
    f2 = font(pdf, "Courier")
    # Tiling pattern without Resources; its content uses /F2 from the page.
    pattern = pdf.stream(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 "
        "/BBox [0 0 120 24] /XStep 120 /YStep 24",
        "0.8 0.2 0.2 rg 0 0 120 24 re f BT /F2 10 Tf 4 8 Td (pattern) Tj ET",
    )
    content = "/Pattern cs /P1 scn 56 560 400 160 re f\n" + text_lines(
        ["Pattern page (synthetic)"]
    )
    stream = pdf.stream("", content)
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Resources << /Font << /F1 {f1} 0 R "
        f"/F2 {f2} 0 R >> /Pattern << /P1 {pattern} 0 R >> "
        "/ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic pattern page"))


def regression_inline_javascript_next():
    pdf = Pdf()
    f1 = font(pdf)
    stream = pdf.stream("", text_lines(["Action page (synthetic)"] + LOREM))
    annot = pdf.add(
        "<< /Type /Annot /Subtype /Link /Rect [56 700 256 720] "
        "/A << /S /GoTo /D [0 /Fit] "
        "/Next << /S /JavaScript /JS (app.alert\\('synthetic'\\)) >> >> >>"
    )
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Annots [{annot} 0 R] "
        f"/Resources << /Font << /F1 {f1} 0 R >> /ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic inline action page"))


def javascript_and_attachment():
    pdf = Pdf()
    f1 = font(pdf)
    stream = pdf.stream("", text_lines(["Script page (synthetic)"] + LOREM))
    embedded = pdf.stream(
        "/Type /EmbeddedFile /Params << /Size 24 >>",
        "synthetic attachment text\n",
    )
    filespec = pdf.add(
        f"<< /Type /Filespec /F (synthetic-note.txt) /EF << /F {embedded} 0 R >> >>"
    )
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R "
        f"/Resources << /Font << /F1 {f1} 0 R >> /ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(
        f"<< /Type /Catalog /Pages {pages} 0 R "
        "/OpenAction << /S /JavaScript /JS (app.alert\\('synthetic'\\)) >> "
        f"/Names << /EmbeddedFiles << /Names [(synthetic-note.txt) "
        f"{filespec} 0 R] >> >> >>"
    )
    return pdf.build(catalog, info(pdf, "Synthetic script and attachment page"))


def reused_form_xobject():
    pdf = Pdf()
    f1 = font(pdf)
    form = pdf.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 40] "
        f"/Resources << /Font << /F1 {f1} 0 R >> /ProcSet [/PDF /Text] >>",
        "0.2 0.4 0.8 rg 0 0 200 40 re f BT /F1 12 Tf 8 16 Td (reused form) Tj ET",
    )
    content = (
        text_lines(["Form page (synthetic)"])
        + "\nq 1 0 0 1 56 620 cm /Fm1 Do Q"
        + "\nq 1 0 0 1 56 560 cm /Fm1 Do Q\n"
    )
    stream = pdf.stream("", content)
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Resources << /Font << /F1 {f1} 0 R >> "
        f"/XObject << /Fm1 {form} 0 R >> /ProcSet [/PDF /Text] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic reused form page"))


# 8x8 solid red (CMYK 0,255,255,0) JPEGs with known values.
# Transform 0 stores inverted Adobe CMYK samples; transform 2 stores YCCK.
# Both must decode to red, not cyan. The bytes are embedded so this
# script stays standard-library only.
CMYK_JPEG_TRANSFORM_0 = base64.b64decode(
    "/9j/7gAOQWRvYmUAZAAAAAAA/9sAQwACAQEBAQECAQEBAgICAgIEAwICAgIFBAQDBAYFBgYGBQYGBgcJCAYHCQcGBggLCAkKCgoKCgYICwwLCgwJCgoK/8AAFAgACAAIBEMRAE0RAFkRAEsRAP/EAB8AAAEFAQEBAQEBAAAAAAAAAAABAgMEBQYHCAkKC//EALUQAAIBAwMCBAMFBQQEAAABfQECAwAEEQUSITFBBhNRYQcicRQygZGhCCNCscEVUtHwJDNicoIJChYXGBkaJSYnKCkqNDU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6g4SFhoeIiYqSk5SVlpeYmZqio6Slpqeoqaqys7S1tre4ubrCw8TFxsfIycrS09TV1tfY2drh4uPk5ebn6Onq8fLz9PX29/j5+v/aAA4EQwBNAFkASwAAPwD9/K/n/r+f+v38r//Z"
)
CMYK_JPEG_TRANSFORM_2 = base64.b64decode(
    "/9j/7gAOQWRvYmUAZAAAAAAC/9sAQwACAQEBAQECAQEBAgICAgIEAwICAgIFBAQDBAYFBgYGBQYGBgcJCAYHCQcGBggLCAkKCgoKCgYICwwLCgwJCgoK/9sAQwECAgICAgIFAwMFCgcGBwoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoK/8AAFAgACAAIBAERAAIRAQMRAQQRAP/EABUAAQEAAAAAAAAAAAAAAAAAAAgJ/8QAFBABAAAAAAAAAAAAAAAAAAAAAP/EABUBAQEAAAAAAAAAAAAAAAAAAAgK/8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAA4EAQACEQMRBAAAPwBmFYn/AF/H/9k="
)


def cmyk_jpeg():
    pdf = Pdf()
    f1 = font(pdf)
    images = []
    for data in (CMYK_JPEG_TRANSFORM_0, CMYK_JPEG_TRANSFORM_2):
        images.append(
            pdf.stream(
                "/Type /XObject /Subtype /Image /Width 8 /Height 8 "
                "/ColorSpace /DeviceCMYK /BitsPerComponent 8 "
                "/Filter /DCTDecode",
                data,
                compress=False,
            )
        )
    content = (
        text_lines(["CMYK JPEG page (synthetic)"])
        + "\nq 80 0 0 80 56 620 cm /Im1 Do Q"
        + "\nq 80 0 0 80 160 620 cm /Im2 Do Q\n"
    )
    stream = pdf.stream("", content)
    page = pdf.add(
        "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 595 842] "
        f"/Contents {stream} 0 R /Resources << /Font << /F1 {f1} 0 R >> "
        f"/XObject << /Im1 {images[0]} 0 R /Im2 {images[1]} 0 R >> "
        "/ProcSet [/PDF /Text /ImageC] >> >>"
    )
    pages = pdf.add(f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
    pdf.objects[page - 1] = pdf.objects[page - 1].replace(
        b"{pages}", str(pages).encode()
    )
    catalog = pdf.add(f"<< /Type /Catalog /Pages {pages} 0 R >>")
    return pdf.build(catalog, info(pdf, "Synthetic CMYK JPEG page"))


FIXTURES = {
    "business-document.pdf": business_document,
    "lecture-slides.pdf": lecture_slides,
    "manual.pdf": manual,
    "specification.pdf": specification,
    "latex-paper.pdf": latex_paper,
    "print-to-pdf.pdf": print_to_pdf,
    "scanned-document.pdf": scanned_document,
    "photo-image.pdf": photo_image,
    "form-fields.pdf": form_fields,
    "annotations.pdf": annotations,
    "structured.pdf": structured,
    "signed.pdf": signed,
    "javascript-and-attachment.pdf": javascript_and_attachment,
    "reused-form-xobject.pdf": reused_form_xobject,
    "cmyk-jpeg.pdf": cmyk_jpeg,
    "regression-small-cm.pdf": regression_small_cm,
    "regression-rotate-zero.pdf": regression_rotate_zero,
    "regression-named-colorspace-image.pdf": regression_named_colorspace_image,
    "regression-pattern-content.pdf": regression_pattern_content,
    "regression-inline-javascript-next.pdf": regression_inline_javascript_next,
}


def main():
    out_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, builder in FIXTURES.items():
        (out_dir / name).write_bytes(builder())
        print(f"wrote {name}")

    # Empty user password, owner password set: opens without a password
    # but carries permission restrictions.
    qpdf = shutil.which("qpdf")
    plain = out_dir / "business-document.pdf"
    encrypted = out_dir / "encrypted-empty-user-password.pdf"
    if qpdf:
        subprocess.run(
            [qpdf, "--encrypt", "", "owner", "256", "--", str(plain), str(encrypted)],
            check=True,
        )
        print("wrote encrypted-empty-user-password.pdf")
    else:
        print(
            "qpdf not found; skipped encrypted-empty-user-password.pdf", file=sys.stderr
        )


if __name__ == "__main__":
    main()
