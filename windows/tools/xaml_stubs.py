# Emits C# stubs for what the XAML compiler would generate (InitializeComponent,
# x:Name fields) plus an uncalled method that wires every XAML event handler,
# so the code-behind and its handler signatures type-check without WinUI's
# XAML compiler (which only runs on Windows).
import sys, pathlib, xml.etree.ElementTree as ET

X = "http://schemas.microsoft.com/winfx/2006/xaml"
P = "http://schemas.microsoft.com/winfx/2006/xaml/presentation"
EVENTS = {"Click", "Checked", "SelectionChanged", "SizeChanged", "DoubleTapped", "ContextRequested",
          "KeyDown", "QuerySubmitted", "ItemClick", "Navigated", "BackRequested", "Closed", "Invoked",
          "NearEnd", "Loaded", "Unchecked", "Toggled", "TextChanged"}
app = pathlib.Path(sys.argv[1])
out = pathlib.Path(sys.argv[2])
lines = ["#nullable disable", "#pragma warning disable CS0169, CS0649, CS8618, CS0414",
         "using Microsoft.UI.Xaml;", "using Microsoft.UI.Xaml.Controls;", "using Microsoft.UI.Xaml.Media;",
         "using Microsoft.UI.Xaml.Documents;", "using Microsoft.UI.Xaml.Input;"]

def cs_type(tag):
    uri, local = tag[1:].split("}")
    if uri == P:
        return local
    if uri.startswith("using:"):
        return f"global::{uri[len('using:'):]}.{local}"
    raise SystemExit(f"unknown xmlns {uri}")

count = 0
for xaml in sorted(app.rglob("*.xaml")):
    if any(p in ("bin", "obj") for p in xaml.parts):
        continue
    root = ET.parse(xaml).getroot()
    cls = root.get(f"{{{X}}}Class")
    if not cls:
        continue
    ns, name = cls.rsplit(".", 1)
    fields, wires = [], []
    for el in root.iter():
        if "}" not in el.tag or "." in el.tag.split("}")[1]:
            continue  # property elements like Grid.RowDefinitions
        t = cs_type(el.tag)
        n = el.get(f"{{{X}}}Name")
        if n and el is not root:
            fields.append(f"    private {t} {n};")
        for attr, value in el.attrib.items():
            if attr in EVENTS and not value.startswith("{"):
                target = "this" if el is root else f"(({t})null)"
                wires.append(f"        {target}.{attr} += {value};")
    lines += [f"namespace {ns}", "{", f"    partial class {name}", "    {",
              "        private void InitializeComponent() { }",
              *["    " + f for f in fields],
              "        private void __CheckXamlEvents()", "        {", *["    " + w for w in wires], "        }",
              "    }", "}"]
    count += 1
out.write_text("\n".join(lines) + "\n")
print(f"stubs for {count} XAML classes -> {out}")
