"""Reúne las licencias de los componentes de terceros. Uso: licencias.py <salida> <plataforma de Rust>"""
import json, pathlib, subprocess, sys

root = pathlib.Path(__file__).resolve().parent.parent
data = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--filter-platform", sys.argv[2]],
    cwd=root, check=True, capture_output=True).stdout)
nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
packages = {p["id"]: p for p in data["packages"]}
used, pending = set(), [data["resolve"]["root"]]
while pending:
    node = pending.pop()
    if node not in used:
        used.add(node)
        pending += [d["pkg"] for d in nodes[node]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
# Los propios no llevan licencia de terceros.
used = {i for i in used if packages[i]["source"]}

parts, texts = ["Componentes de terceros incluidos en esta versión en Rust de los complementos del SGD.\n"], {}
def add(title, files):
    parts.append(f"\n{'=' * 78}\n{title}\n{'=' * 78}\n")
    for f in files:
        text = f.read_text("utf-8", errors="replace").strip()
        # Muchos paquetes repiten la misma licencia: se remite a la primera.
        parts.append(f"(Mismo texto que en {texts[text]}.)\n" if text in texts else text + "\n")
        texts.setdefault(text, title)

pdfium = root / "vendor/pdfium-licencias"
add("PDFium 162.0.8230", [pdfium / "LICENSE", *sorted((pdfium / "licenses").iterdir())])
add("Inter 4.1 (tipo de letra)", [root / "recursos/fuentes/LICENSE-Inter.txt"])
add("Phosphor Icons 2.1.2", [root / "recursos/fuentes/LICENSE-Phosphor.txt"])
missing = []
# El texto común de la Apache 2.0, de un paquete que lo trae y que usan todos los sistemas.
apache = next(pathlib.Path(p["manifest_path"]).parent / "LICENSE-APACHE"
              for p in packages.values() if p["name"] == "bitflags")
for p in sorted((packages[i] for i in used), key=lambda p: p["name"]):
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir()
                   if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "UNLICENSE", "NOTICE")))
    if not files and "Apache-2.0" in (p["license"] or ""):
        # El paquete publicado no trae el texto: se usa la opción Apache 2.0, cuyo texto es común.
        parts.append(f"\n{p['name']}: {', '.join(p['authors'])}. {p['repository'] or ''}\n")
        files = [apache]
    title = f"{p['name']} {p['version']} ({p['license']})"
    if p["name"] == "alloc-stdlib":
        # Es del mismo repositorio que alloc-no-stdlib, que sí trae el texto.
        sibling = next(q for q in packages.values() if q["name"] == "alloc-no-stdlib")
        assert sibling["repository"] == p["repository"], "ya no comparten repositorio"
        files = [pathlib.Path(sibling["manifest_path"]).parent / "LICENSE"]
    if not files:
        missing.append(p["name"])
    add(title, files)
    if "MPL-2.0" in (p["license"] or ""):
        # La MPL pide decir dónde está el código fuente.
        parts.append(f"\nSe usa sin modificar. Código fuente: https://crates.io/crates/{p['name']}/{p['version']}\n")
pathlib.Path(sys.argv[1]).write_text("".join(parts), "utf-8-sig")
if missing:
    sys.exit(f"Falta el texto de licencia de: {', '.join(missing)}")
print(f"{len(used)} paquetes, todos con su licencia")
