"""Escreve a imagem da tela escondida no arquivo que a DLL compila."""
import sys

data = open(sys.argv[1], "rb").read()
rows = (data[i : i + 20] for i in range(0, len(data), 20))
body = ",\n".join(", ".join(f"0x{b:02x}" for b in row) for row in rows)
with open(sys.argv[2], "w", newline="\n") as out:
    out.write(
        '#include "pch.h"\n#include "./img.h"\n\n'
        f"const unsigned char g_img[] = {{\n{body}\n}};\n\n"
        "const long long g_imgLen = sizeof(g_img);\n"
    )
