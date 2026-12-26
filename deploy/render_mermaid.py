"""Render every Markdown diagram with local Mermaid and a Chromium browser."""
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

browser, library = sys.argv[1:]
blocks = [
    (str(path), index, source)
    for path in [Path("README.md"), *sorted(Path("docs").rglob("*.md"))]
    for index, source in enumerate(re.findall(r"^```mermaid\s*\n(.*?)^```", path.read_text(), re.M | re.S), 1)
]
if not blocks:
    sys.exit("No diagrams found")
with tempfile.TemporaryDirectory() as folder:
    page = Path(folder) / "render.html"
    page.write_text('<meta charset="utf-8"><pre id="result"></pre><script src="' +
                    Path(library).resolve(strict=True).as_uri() + '"></script><script>const blocks=' +
                    json.dumps(blocks).replace("<",r"\u003c") + r""";
mermaid.initialize({startOnLoad:false,securityLevel:"strict"});
(async()=>{
  const output = document.getElementById("result");
  let ok=0;
  for (const [i,[file,n,source]] of blocks.entries()) {
    try {
      const {svg}=await mermaid.render("diagram"+i,source);
      if(!svg.includes("<svg")) throw Error("Missing SVG");
      ok++;
    } catch(e) {output.textContent+=file+" #"+n+" "+e.message.slice(0,220)+"\n";}
  }
  output.textContent+=ok+"/"+blocks.length;
})();
</script>""")
    dom = subprocess.run([browser, "--headless", "--disable-gpu", "--no-first-run",
                          "--disable-background-networking", "--user-data-dir="+folder+"/profile",
                          "--virtual-time-budget=60000", "--dump-dom", page.as_uri()],
                         check=True, capture_output=True, text=True, timeout=120).stdout
    result = dom.partition('<pre id="result">')[2].partition("</pre>")[0]
    print(result[:2000])
    if result != f"{len(blocks)}/{len(blocks)}":
        sys.exit("Mermaid rendering failed")
