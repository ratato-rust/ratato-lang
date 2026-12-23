"""Сборка локального VSIX без npm и сети."""
import json
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

root = Path(__file__).parent
manifest = json.loads((root / "package.json").read_text())
version = manifest["version"]
engine = manifest["engines"]["vscode"]
with ZipFile(root / f"ratato-{version}.vsix", "w", ZIP_DEFLATED) as archive:
    for name in ("package.json", "language.json", "syntaxes/ratato.json",
                 "snippets.json", "extension.js", "suggest.js"):
        if name.endswith(".json"):
            json.loads((root / name).read_text())
        archive.write(root / name, "extension/" + name)
    archive.writestr("[Content_Types].xml", """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="json" ContentType="application/json"/>
<Default Extension="js" ContentType="application/javascript"/>
<Default Extension="vsixmanifest" ContentType="text/xml"/>
</Types>""")
    archive.writestr("extension.vsixmanifest", f"""<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
<Metadata>
<Identity Language="en-US" Id="ratato" Publisher="ratato" Version="{version}"/>
<DisplayName>Ratato</DisplayName><Description>{manifest['description']}</Description>
<Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="{engine}"/></Properties>
</Metadata>
<Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation>
<Dependencies/>
<Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/></Assets>
</PackageManifest>""")
