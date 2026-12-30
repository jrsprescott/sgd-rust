"""Comprueba que cada ejecutable de la entrega encuentra sus bibliotecas en una PC recién instalada.

Uso: dependencias.py <carpeta>. Una biblioteca vale si va junto al ejecutable o si es parte de Windows 10.
"""
import pathlib, struct, sys

# Bibliotecas que trae cualquier Windows 10 de 64 bits. Ampliar solo tras comprobarlo en la documentación.
WINDOWS = {n + ".dll" for n in """
advapi32 dxgi opengl32 setupapi bcrypt bcryptprimitives cfgmgr32 combase comctl32 comdlg32 crypt32 cryptnet cryptui dbghelp dwmapi gdi32
gdiplus imm32 iphlpapi kernel32 msimg32 ncrypt ntdll ole32 oleacc oleaut32 winscard propsys psapi rpcrt4 secur32 shcore shell32 shlwapi
uiautomationcore user32 userenv uxtheme version winhttp winmm winspool wintrust ws2_32 wldap32
""".split()} | {"winspool.drv"}


def imports(path):
    data = path.read_bytes()
    pe = struct.unpack_from("<I", data, 60)[0]
    assert data[pe:pe + 4] == b"PE\0\0" and struct.unpack_from("<H", data, pe + 24)[0] == 0x20B, f"{path}: no es de 64 bits"
    count, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    sections = [struct.unpack_from("<8sIIII", data, pe + 24 + optional + 40 * i) for i in range(count)]

    def offset(rva):
        return next(rva - s[2] + s[4] for s in sections if s[2] <= rva < s[2] + max(s[1], s[3]))

    names = []
    # Tabla normal y de carga diferida: posición en el directorio, tamaño de entrada y campo del nombre.
    for slot, size, field in ((1, 20, 12), (13, 32, 4)):
        rva = struct.unpack_from("<I", data, pe + 24 + 112 + 8 * slot)[0]
        at = offset(rva) if rva else None
        while at is not None and (name := struct.unpack_from("<I", data, at + field)[0]):
            start = offset(name)
            names.append(data[start:data.index(b"\0", start)].decode().lower())
            at += size
    return names


root = pathlib.Path(sys.argv[1])
files = [f for f in root.rglob("*") if f.suffix.lower() in (".exe", ".dll")]
assert files, "no hay ejecutables que comprobar"
missing = []
for file in files:
    beside = {f.name.lower() for f in file.parent.iterdir()}
    for name in imports(file):
        if name not in beside and name not in WINDOWS and not name.startswith("api-ms-win-"):
            missing.append(f"{file.relative_to(root)} necesita {name}")
if missing:
    sys.exit("Faltan dependencias:\n" + "\n".join(missing))
print(f"{len(files)} ejecutables con todas sus dependencias")
