"""Escribe el fragmento de WiX con todos los archivos de FirmaPe. Uso: archivos.py <dist> <salida.wxs>"""
import hashlib, pathlib, sys
from xml.sax.saxutils import quoteattr

root, ids = pathlib.Path(sys.argv[1]).resolve() / "FirmaPe", []


def name_id(prefix, path):
    return prefix + hashlib.sha256(path.relative_to(root.parent).as_posix().encode()).hexdigest()[:16]


def folder(path):
    out = [f"<Directory Id={quoteattr(name_id('d', path))} Name={quoteattr(path.name)}>"]
    for f in sorted(path.iterdir()):
        if f.is_dir():
            out += folder(f)
        else:
            ids.append(name_id("c", f))
            out.append(f'<Component Id="{ids[-1]}" Guid="*" Win64="yes">'
                       f'<File Id="{name_id("f", f)}" Source={quoteattr(str(f))} KeyPath="yes" /></Component>')
    return out + ["</Directory>"]


tree = "\n".join(folder(root))
refs = "\n".join(f'<ComponentRef Id="{i}" />' for i in ids)
pathlib.Path(sys.argv[2]).write_text(f"""<?xml version="1.0" encoding="utf-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
<Fragment><DirectoryRef Id="Carpeta">
{tree}
</DirectoryRef></Fragment>
<Fragment><ComponentGroup Id="FirmaPe">
{refs}
</ComponentGroup></Fragment>
</Wix>
""", "utf-8")
print(f"{len(ids)} archivos de FirmaPe")
