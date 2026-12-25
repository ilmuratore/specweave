#!/usr/bin/env python3
"""Generates the PDF fixtures of the specweave_docs tests: python3 generate.py"""

from pathlib import Path

HERE = Path(__file__).resolve().parent


def escape(text: str) -> str:
    return text.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")


def pdf(pages: list[list], outline: list[tuple[str, int, list[tuple[str, int]]]]) -> bytes:
    """pages: per page, lines of text one under the other, or (x, y, text) placed at a position
    in 10-point type; outline: (title, page, children) with 0-based pages."""
    objects: list[bytes] = []

    def add(body: str) -> int:
        objects.append(body.encode("latin-1"))
        return len(objects)

    catalog = add("")
    pages_obj = add("")
    font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
    page_ids = []
    for lines in pages:
        if lines and isinstance(lines[0], tuple):
            text = " ".join(f"BT /F1 10 Tf {x} {y} Td ({escape(line)}) Tj ET" for x, y, line in lines)
        else:
            text = "BT /F1 12 Tf 72 720 Td 16 TL " + " ".join(f"({escape(line)}) '" for line in lines) + " ET"
        stream = add(f"<< /Length {len(text.encode('latin-1'))} >>\nstream\n{text}\nendstream")
        page_ids.append(
            add(
                f"<< /Type /Page /Parent {pages_obj} 0 R /MediaBox [0 0 612 792] "
                f"/Resources << /Font << /F1 {font} 0 R >> >> /Contents {stream} 0 R >>"
            )
        )
    objects[pages_obj - 1] = (
        f"<< /Type /Pages /Kids [{' '.join(f'{p} 0 R' for p in page_ids)}] /Count {len(page_ids)} >>"
    ).encode("latin-1")

    outline_ref = ""
    if outline:
        root = add("")
        items = []
        for title, page, children in outline:
            item = add("")
            kids = []
            for child_title, child_page in children:
                kids.append((add(""), child_title, child_page))
            items.append((item, title, page, kids))

        def item_body(obj, title, page, parent, prev, next_, kids):
            body = f"<< /Title ({title}) /Parent {parent} 0 R /Dest [{page_ids[page]} 0 R /XYZ 0 792 0]"
            if prev:
                body += f" /Prev {prev} 0 R"
            if next_:
                body += f" /Next {next_} 0 R"
            if kids:
                body += f" /First {kids[0][0]} 0 R /Last {kids[-1][0]} 0 R /Count {len(kids)}"
            objects[obj - 1] = (body + " >>").encode("latin-1")

        for index, (item, title, page, kids) in enumerate(items):
            prev = items[index - 1][0] if index > 0 else None
            next_ = items[index + 1][0] if index + 1 < len(items) else None
            item_body(item, title, page, root, prev, next_, kids)
            for kid_index, (kid, kid_title, kid_page) in enumerate(kids):
                kid_prev = kids[kid_index - 1][0] if kid_index > 0 else None
                kid_next = kids[kid_index + 1][0] if kid_index + 1 < len(kids) else None
                item_body(kid, kid_title, kid_page, item, kid_prev, kid_next, [])
        objects[root - 1] = (
            f"<< /Type /Outlines /First {items[0][0]} 0 R /Last {items[-1][0]} 0 R /Count {len(items)} >>"
        ).encode("latin-1")
        outline_ref = f" /Outlines {root} 0 R"
    objects[catalog - 1] = f"<< /Type /Catalog /Pages {pages_obj} 0 R{outline_ref} >>".encode("latin-1")

    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root {catalog} 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


(HERE / "manual.pdf").write_bytes(
    pdf(
        [
            ["1 Introduction", "This manual describes the processor."],
            ["12.11.1 Microcode Update", "A microcode update contains encrypted data."],
            ["The processor signature selects the update.", "Verifica della firma del processore."],
        ],
        [("1 Introduction", 0, []), ("12 Processor Management", 1, [("12.11.1 Microcode Update", 1)])],
    )
)
(HERE / "plain.pdf").write_bytes(pdf([["A page without bookmarks about interrupt routing."]], []))

# A manual page layout: a running header, a table that goes on on the next page under a
# "(Contd.)" caption, a cell on two lines, two sections on one page and a paragraph that goes on
# on the next page.
(HERE / "table.pdf").write_bytes(
    pdf(
        [
            [
                (400, 760, "Test Manual 9-1"),
                (50, 700, "9.1.1 Update Header"),
                (50, 680, "The header is 48 bytes and is followed by the"),
                (50, 669, "update data."),
                (50, 640, "Table 9-1. Update Header Fields"),
                (50, 620, "Header Version 0 4"),
                (200, 620, "Version of the header."),
                (50, 600, "Update Revision 4 4"),
                (200, 600, "Revision of the"),
                (200, 589, "update."),
            ],
            [
                (400, 760, "Test Manual 9-2"),
                (50, 700, "Table 9-1. Update Header Fields (Contd.)"),
                (50, 680, "Date 8 4"),
                (200, 680, "Date of the update."),
                (50, 660, "Checksum 12 4"),
                (200, 660, "Checksum of the"),
                (200, 649, "update."),
                (50, 610, "9.1.2 Loading"),
                (50, 590, "The loader writes the address of the update data to the"),
            ],
            [
                (400, 760, "Test Manual 9-3"),
                (50, 700, "trigger register and reads back the revision."),
                (50, 670, "9.2 Other Topics"),
                (50, 650, "Nothing else is described here."),
            ],
        ],
        [],
    )
)
