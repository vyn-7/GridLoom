#!/usr/bin/env python3
"""Generate the synthetic workbook fixtures used by gridloom-core tests.

This script uses only the Python standard library. It writes small, valid
OOXML packages directly so every fixture is reproducible and safe to publish.
No fixture contains private or customer data, and no macro is ever executed.

Fixtures produced
-----------------
simple.xlsx           Values and basic formulas on one sheet.
multi_sheet.xlsx      Cross-sheet, quoted-sheet, absolute/mixed and 3D refs,
                      plus hidden and very-hidden sheets.
defined_names.xlsx    Workbook-level and sheet-scoped defined names.
external_refs.xlsx    External workbook references in formula text.
dynamic.xlsx          INDIRECT, OFFSET and CHOOSE constructs.
structured.xlsx       A real table part plus structured references.
shared_formula.xlsx   A shared formula group spanning several cells.
no_formulas.xlsx      Values only; negative control.
evil_strings.xlsx     HTML/script looking sheet and cell text for escaping tests.
unresolved_formula.xlsx Valid package with formula text the parser cannot parse.
legacy.xls            Synthetic placeholder for an unsupported spreadsheet format.
malformed.xlsx        Not a valid package; for graceful failure tests.

The .xlsm VBA fixture is vendored from calamine's MIT-licensed test suite and
is described in fixtures/NOTICE.md instead of being generated here.
"""

from __future__ import annotations

import sys
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

FIXTURE_DIR = Path(__file__).resolve().parent.parent / "fixtures"

NS_MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
NS_REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
NS_PKG_REL = "http://schemas.openxmlformats.org/package/2006/relationships"


def col_letters(index: int) -> str:
    """1-based column index to letters."""
    out = ""
    n = index
    while n > 0:
        n, rem = divmod(n - 1, 26)
        out = chr(ord("A") + rem) + out
    return out


def cell_number(ref: str, value: int | float) -> str:
    return f'<c r="{ref}"><v>{value}</v></c>'


def cell_text(ref: str, value: str) -> str:
    return f'<c r="{ref}" t="inlineStr"><is><t xml:space="preserve">{escape(value)}</t></is></c>'


def cell_formula(ref: str, formula: str, shared: str = "") -> str:
    return f'<c r="{ref}"><f{shared}>{escape(formula)}</f></c>'


def sheet_xml(rows: list[str], tail: str = "") -> str:
    joined = "".join(rows)
    return (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<worksheet xmlns="{NS_MAIN}" xmlns:r="{NS_REL}">'
        f"<sheetData>{joined}</sheetData>{tail}</worksheet>"
    )


def row_xml(index: int, cells: list[str]) -> str:
    return f'<row r="{index}">{"".join(cells)}</row>'


class Workbook:
    def __init__(self) -> None:
        # (name, state or None, xml) in workbook order.
        self.sheets: list[tuple[str, str | None, str]] = []
        self.defined_names: list[tuple[str, str | None, str]] = []
        self.tables: list[dict[str, object]] = []
        self.macro_enabled = False

    def add_sheet(
        self, name: str, xml: str, state: str | None = None
    ) -> int:
        self.sheets.append((name, state, xml))
        return len(self.sheets)

    def add_defined_name(self, name: str, ref: str, local_sheet_id: int | None = None) -> None:
        self.defined_names.append((name, ref, local_sheet_id))

    def save(self, path: Path) -> None:
        sheet_overrides = "".join(
            f'<Override PartName="/xl/worksheets/sheet{i}.xml" '
            'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
            for i in range(1, len(self.sheets) + 1)
        )
        table_overrides = "".join(
            f'<Override PartName="/xl/tables/table{i}.xml" '
            'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/>'
            for i in range(1, len(self.tables) + 1)
        )
        main_content_type = (
            "application/vnd.ms-excel.sheet.macroEnabled.main+xml"
            if self.macro_enabled
            else "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
        )
        content_types = (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            f'<Override PartName="/xl/workbook.xml" ContentType="{main_content_type}"/>'
            f"{sheet_overrides}{table_overrides}"
            '<Override PartName="/xl/styles.xml" '
            'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>'
            "</Types>"
        )
        root_rels = (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            f'<Relationships xmlns="{NS_PKG_REL}">'
            '<Relationship Id="rId1" '
            'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
            'Target="xl/workbook.xml"/>'
            "</Relationships>"
        )

        sheet_entries = []
        workbook_rels = []
        for i, (name, state, _) in enumerate(self.sheets, start=1):
            state_attr = f' state="{state}"' if state else ""
            sheet_entries.append(
                f'<sheet name="{escape(name)}" sheetId="{i}"{state_attr} r:id="rId{i}"/>'
            )
            workbook_rels.append(
                f'<Relationship Id="rId{i}" '
                'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" '
                f'Target="worksheets/sheet{i}.xml"/>'
            )
        workbook_rels.append(
            f'<Relationship Id="rId{len(self.sheets) + 1}" '
            'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" '
            'Target="styles.xml"/>'
        )
        names_xml = ""
        if self.defined_names:
            entries = "".join(
                f'<definedName name="{escape(name)}"'
                + (f' localSheetId="{local}"' if local is not None else "")
                + f">{escape(ref)}</definedName>"
                for name, ref, local in self.defined_names
            )
            names_xml = f"<definedNames>{entries}</definedNames>"
        workbook_xml = (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            f'<workbook xmlns="{NS_MAIN}" xmlns:r="{NS_REL}">'
            f"<sheets>{''.join(sheet_entries)}</sheets>{names_xml}"
            "</workbook>"
        )
        workbook_rels_xml = (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            f'<Relationships xmlns="{NS_PKG_REL}">{"".join(workbook_rels)}</Relationships>'
        )
        styles = (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            f'<styleSheet xmlns="{NS_MAIN}">'
            '<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>'
            '<fills count="1"><fill><patternFill patternType="none"/></fill></fills>'
            '<borders count="1"><border/></borders>'
            '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>'
            '<cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs>'
            "</styleSheet>"
        )

        path.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
            def write_member(name: str, data: str) -> None:
                # Fixed metadata keeps regenerated fixtures byte-identical
                # across runs so tests and recorded hashes stay stable.
                info = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = 0o644 << 16
                archive.writestr(info, data)

            write_member("[Content_Types].xml", content_types)
            write_member("_rels/.rels", root_rels)
            write_member("xl/workbook.xml", workbook_xml)
            write_member("xl/_rels/workbook.xml.rels", workbook_rels_xml)
            write_member("xl/styles.xml", styles)
            for i, (_, _, xml) in enumerate(self.sheets, start=1):
                write_member(f"xl/worksheets/sheet{i}.xml", xml)
            for i, table in enumerate(self.tables, start=1):
                sheet_index = int(table["sheet"])  # type: ignore[arg-type]
                write_member(
                    f"xl/worksheets/_rels/sheet{sheet_index}.xml.rels",
                    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                    f'<Relationships xmlns="{NS_PKG_REL}">'
                    '<Relationship Id="rId1" '
                    'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" '
                    f'Target="../tables/table{i}.xml"/>'
                    "</Relationships>",
                )
                columns = table["columns"]
                column_entries = "".join(
                    f'<tableColumn id="{j}" name="{escape(str(name))}"/>'
                    for j, name in enumerate(columns, start=1)  # type: ignore[arg-type]
                )
                write_member(
                    f"xl/tables/table{i}.xml",
                    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                    f'<table xmlns="{NS_MAIN}" id="{i}" name="{escape(str(table["name"]))}" '
                    f'displayName="{escape(str(table["name"]))}" ref="{table["ref"]}" '
                    'totalsRowShown="0">'
                    f'<autoFilter ref="{table["ref"]}"/>'
                    f'<tableColumns count="{len(columns)}">{column_entries}</tableColumns>'  # type: ignore[arg-type]
                    '<tableStyleInfo name="TableStyleMedium2" showRowStripes="1"/>'
                    "</table>",
                )


def write_simple() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Sheet1",
        sheet_xml(
            [
                row_xml(1, [cell_number("A1", 10), cell_number("B1", 20), cell_formula("C1", "A1+B1")]),
                row_xml(2, [cell_number("A2", 30), cell_number("B2", 40), cell_formula("C2", "SUM(A1:B2)")]),
                row_xml(3, [cell_formula("C3", "C1*2")]),
            ]
        ),
    )
    wb.save(FIXTURE_DIR / "simple.xlsx")


def write_multi_sheet() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Inputs",
        sheet_xml(
            [
                row_xml(1, [cell_number("A1", 100)]),
                row_xml(2, [cell_number("A2", 200)]),
            ]
        ),
    )
    wb.add_sheet(
        "My Data",
        sheet_xml([row_xml(2, [cell_number("B2", 7)])]),
    )
    wb.add_sheet(
        "Calc",
        sheet_xml(
            [
                row_xml(
                    1,
                    [
                        cell_formula("A1", "Inputs!A1"),
                        cell_formula("A2", "SUM(Inputs!A1:A2)"),
                        cell_formula("A3", "'My Data'!B2"),
                        cell_formula("A4", "$A$1"),
                        cell_formula("A5", "A$1+$A2"),
                        cell_formula("A6", "SUM(Inputs:Summary!A1)"),
                    ],
                ),
            ]
        ),
    )
    wb.add_sheet(
        "Summary",
        sheet_xml([row_xml(1, [cell_number("A1", 1)])]),
    )
    wb.add_sheet(
        "Hidden Sheet",
        sheet_xml([row_xml(1, [cell_number("A1", 1)])]),
        state="hidden",
    )
    wb.add_sheet(
        "Very Hidden",
        sheet_xml([row_xml(1, [cell_number("A1", 2)])]),
        state="veryHidden",
    )
    wb.save(FIXTURE_DIR / "multi_sheet.xlsx")


def write_defined_names() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Sheet1",
        sheet_xml(
            [
                row_xml(1, [cell_number("A1", 10), cell_number("B1", 0.2)]),
                row_xml(2, [cell_number("A2", 20)]),
                row_xml(3, [cell_number("A3", 30)]),
                row_xml(4, [cell_number("A4", 40)]),
                row_xml(5, [cell_number("A5", 50)]),
                row_xml(6, [cell_formula("C1", "TaxRate*100")]),
                row_xml(7, [cell_formula("C2", "SUM(SalesData)")]),
                row_xml(8, [cell_formula("C3", "ConstantName+1")]),
            ]
        ),
    )
    wb.add_defined_name("TaxRate", "'Sheet1'!$B$1")
    wb.add_defined_name("SalesData", "'Sheet1'!$A$1:$A$5")
    # A defined name holding a constant rather than a reference.
    wb.add_defined_name("ConstantName", "42")
    wb.add_defined_name("LocalOnly", "'Sheet1'!$A$1", local_sheet_id=0)
    wb.save(FIXTURE_DIR / "defined_names.xlsx")


def write_external_refs() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Links",
        sheet_xml(
            [
                row_xml(
                    1,
                    [
                        cell_formula("A1", "'[Budget2024.xlsx]Sheet1'!A1"),
                        cell_formula("A2", "[1]Sheet1!B2"),
                        cell_formula("A3", "SUM([2]Data!C1:C5)"),
                    ],
                ),
            ]
        ),
    )
    wb.save(FIXTURE_DIR / "external_refs.xlsx")


def write_dynamic() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Dynamic",
        sheet_xml(
            [
                row_xml(1, [cell_number("B1", 1), cell_formula("A1", 'INDIRECT("A"&B1)')]),
                row_xml(2, [cell_formula("A2", "OFFSET(A1,1,0)")]),
                row_xml(3, [cell_formula("A3", 'INDIRECT("Sheet2!A1")')]),
                row_xml(4, [cell_formula("A4", "CHOOSE(B1,A1,A2)")]),
            ]
        ),
    )
    wb.save(FIXTURE_DIR / "dynamic.xlsx")


def write_structured() -> None:
    wb = Workbook()
    data_sheet = sheet_xml(
        [
            row_xml(1, [cell_text("A1", "Amount"), cell_text("B1", "Qty")]),
            row_xml(2, [cell_number("A2", 5), cell_number("B2", 1)]),
            row_xml(3, [cell_number("A3", 10), cell_number("B3", 2)]),
            row_xml(4, [cell_number("A4", 15), cell_number("B4", 3)]),
        ],
        tail='<tableParts count="1"><tablePart r:id="rId1"/></tableParts>',
    )
    wb.add_sheet("Data", data_sheet)
    wb.add_sheet(
        "Calc",
        sheet_xml(
            [
                row_xml(1, [cell_formula("A1", "SUM(Table1[Amount])")]),
                row_xml(2, [cell_formula("A2", "Table1[[#Headers],[Amount]]")]),
            ]
        ),
    )
    wb.tables.append(
        {
            "name": "Table1",
            "sheet": 1,
            "ref": "A1:B4",
            "columns": ["Amount", "Qty"],
        }
    )
    wb.save(FIXTURE_DIR / "structured.xlsx")


def write_shared_formula() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Sheet1",
        sheet_xml(
            [
                row_xml(1, [cell_number("A1", 1), cell_number("B1", 2)]),
                row_xml(
                    2,
                    [cell_formula("A2", "A1+B1"), cell_formula("B2", "")],
                ),
                row_xml(3, [cell_formula("A3", "")]),
            ]
        ),
    )
    # Replace the placeholder cells with an explicit shared formula group.
    xml = wb.sheets[0][2]
    xml = xml.replace(
        '<c r="A2"><f>A1+B1</f></c>',
        '<c r="A2"><f t="shared" ref="A2:A3" si="0">A1+B1</f></c>',
    )
    xml = xml.replace('<c r="B2"><f></f></c>', "")
    xml = xml.replace(
        '<c r="A3"><f></f></c>',
        '<c r="A3"><f t="shared" si="0"/></c>',
    )
    wb.sheets[0] = ("Sheet1", None, xml)
    wb.save(FIXTURE_DIR / "shared_formula.xlsx")


def write_no_formulas() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Values",
        sheet_xml(
            [
                row_xml(1, [cell_text("A1", "alpha"), cell_number("B1", 1)]),
                row_xml(2, [cell_text("A2", "beta"), cell_number("B2", 2)]),
            ]
        ),
    )
    wb.save(FIXTURE_DIR / "no_formulas.xlsx")


def write_evil_strings() -> None:
    wb = Workbook()
    evil_sheet = "<script>alert(1)</script>"
    wb.add_sheet(
        evil_sheet,
        sheet_xml(
            [
                row_xml(
                    1,
                    [
                        cell_text("A1", '"><img src=x onerror=alert(1)>'),
                        cell_text("B1", "=HYPERLINK(\"http://example.invalid\",\"x\")"),
                        cell_text("C1", "javascript:alert(1)"),
                    ],
                ),
            ]
        ),
    )
    wb.add_defined_name("EvilName", "0")
    wb.save(FIXTURE_DIR / "evil_strings.xlsx")


def write_unresolved_formula() -> None:
    wb = Workbook()
    wb.add_sheet(
        "Calc",
        sheet_xml(
            [
                row_xml(1, [cell_formula("A1", "SUM("), cell_number("B1", 1)]),
                row_xml(2, [cell_formula("A2", "1+")]),
                row_xml(3, [cell_formula("A3", "B1+1")]),
            ]
        ),
    )
    wb.save(FIXTURE_DIR / "unresolved_formula.xlsx")


def write_unsupported() -> None:
    # Extension-only fixture; the scanner must not attempt to parse it.
    (FIXTURE_DIR / "legacy.xls").write_bytes(
        b"GridLoom synthetic unsupported-format placeholder; not a real BIFF workbook.\n"
    )


def write_malformed() -> None:
    path = FIXTURE_DIR / "malformed.xlsx"
    path.write_bytes(b"PK\x03\x04this is not a valid workbook package")
    (FIXTURE_DIR / "truncated.xlsx").write_bytes(b"")


def main() -> int:
    FIXTURE_DIR.mkdir(parents=True, exist_ok=True)
    write_simple()
    write_multi_sheet()
    write_defined_names()
    write_external_refs()
    write_dynamic()
    write_structured()
    write_shared_formula()
    write_no_formulas()
    write_evil_strings()
    write_unresolved_formula()
    write_unsupported()
    write_malformed()
    print(f"fixtures written to {FIXTURE_DIR}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
