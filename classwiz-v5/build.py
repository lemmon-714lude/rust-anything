#!/usr/bin/env python3
"""Build the single-file ClassWiz Offline Emulator v5.

v5 keeps the v4 single-file shell (HTML, CSS, keypad, model faces, the
unchanged simworker engine and its Casio firmware payload) and replaces the
v4 JavaScript app with the Rust app in this folder, compiled to WebAssembly.

Usage:
    python3 build.py [path/to/991_classwiz_emulator_v4.html] [--out FILE]
"""

from __future__ import annotations

import argparse
import base64
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent
DEFAULT_V4 = ROOT.parent / "991_classwiz_emulator_v4.html"
BUILD_DIR = ROOT / "dist"
WASM_NAME = "classwiz_v5"


def fail(msg: str) -> None:
    print(f"build.py: {msg}", file=sys.stderr)
    raise SystemExit(1)


def find_tool(name: str) -> str:
    env = ROOT / ".cargo-bin" / name
    if env.exists():
        return str(env)
    found = shutil.which(name)
    if found:
        return found
    home = pathlib.Path.home()
    for cand in (home / ".cargo" / "bin" / name, home / ".local" / "bin" / name):
        if cand.exists():
            return str(cand)
    fail(f"`{name}` not found on PATH (needed to build); see README.md")
    return name


def run(cmd: list[str], cwd: pathlib.Path | None = None) -> None:
    print("+", " ".join(cmd))
    res = subprocess.run(cmd, cwd=str(cwd or ROOT))
    if res.returncode != 0:
        fail(f"command failed with exit code {res.returncode}")


def strip_v4_scripts(html: str) -> tuple[str, str]:
    """Return (shell without the two v4 app scripts, the worker-src block)."""
    marker = '<script id="worker-src" type="text/plain">'
    i = html.index(marker)
    j = html.index("</script>", i) + len("</script>")
    worker = html[i:j]

    # after the worker source come the Comlink script and the v4 app script
    k = html.index("<script>", j)
    l = html.index("</script>", k) + len("</script>")
    m = html.index("<script>", l)
    n = html.index("</script>", m) + len("</script>")

    shell = html[:k].rstrip() + "\n" + html[n:].lstrip("\n")
    return shell, worker


V5_BANNER = """<!--
  ClassWiz Offline Emulator v5 - single-file offline build, app in Rust.

  Derived from the v4 build (991_classwiz_emulator_v4.html). The emulation
  engine (simworker v1.1.6), the firmware ROMs, the model assets, the
  presentation shell (HTML/CSS, model faces, keypad) and the Casio
  firmware payload are unchanged from v4.

  BUILD STAMP
    build        v5
    built        2026-12-29
    engine       simworker v1.1.6 (unchanged, byte for byte from v4)
    models       fx-9910CW (FY505) / fx-991CW (EY005) / fx-991EX (CY234)
    app          Rust -> WebAssembly (classwiz-v5 crate, wasm-bindgen)

  WHAT CHANGED IN v5
    - the v4 app script (app2.js) is rewritten in Rust (src/*.rs) and
      compiled to WebAssembly; the page runs no app JavaScript
    - the Comlink client is implemented in Rust (src/comlink.rs): the
      same messages go to the unchanged worker, Comlink.js is not loaded
    - the same features as v4: canvas LCD from the 192x63 buffer, one live
      engine per model, pre-warming, watchdog + retry, focusable keypad
      keys, keyboard map with Shift = second function, self-test, copy
      screen, fullscreen, zoom + pan, theme, key click, CW debug object
    - Content-Security-Policy still proves the "no network access" claim

  Emulation engine: ClassWiz simulator worker (simlib.js/simworker.js) and
  Comlink, as served with the Casio ClassPad web application.
  Original project: https://github.com/CalcWorld/Web-Calc-Emulator
  License: GNU Affero General Public License v3.0
  https://www.gnu.org/licenses/agpl-3.0.html

  FOR STUDYING AND LEARNING PURPOSES ONLY. COMMERCIAL USE IS NOT ALLOWED.
  Calculator firmware (core.dat) remains the property of CASIO COMPUTER CO., LTD.
  This is not a Casio product and is not endorsed by Casio.

  This file performs NO network access. The policy below enforces it.
-->"""


def replace_banner(html: str) -> str:
    start = html.index("<!--")
    end = html.index("-->", start) + 3
    return html[:start] + V5_BANNER + html[end:]


BOOT_SCRIPT = """
<script>
/* ClassWiz v5 app is Rust compiled to WebAssembly. This bootstrap only
   decodes the embedded module bytes and starts it. */
(function () {
  'use strict';
  function fail(err) {
    var msg = err && err.message ? err.message : String(err);
    var boot = document.getElementById('boot');
    var status = document.getElementById('status');
    var dot = document.getElementById('dot');
    if (status) status.textContent = 'Failed to start the app: ' + msg;
    if (boot) boot.dataset.kind = 'err';
    if (dot) dot.className = 'err';
    try { console.error('[classwiz] v5 app failed to start', err); } catch (e) {}
  }
  try {
    var node = document.getElementById('wasm-b64');
    var b64 = node.textContent.replace(/\\s+/g, '');
    var bin = atob(b64);
    var bytes = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    wasm_bindgen(bytes).catch(fail);
  } catch (e) { fail(e); }
})();
</script>
"""


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("v4", nargs="?", default=str(DEFAULT_V4))
    ap.add_argument("--out", default=str(ROOT.parent / "991_classwiz_emulator_v5.html"))
    ap.add_argument("--skip-cargo", action="store_true", help="reuse the existing wasm build")
    args = ap.parse_args()

    v4_path = pathlib.Path(args.v4)
    if not v4_path.exists():
        fail(f"v4 file not found: {v4_path}")
    html = v4_path.read_text(encoding="utf-8")

    cargo = find_tool("cargo")
    wasm_bindgen = find_tool("wasm-bindgen")

    if not args.skip_cargo:
        run([cargo, "build", "--release", "--target", "wasm32-unknown-unknown"])

    wasm_in = ROOT / "target" / "wasm32-unknown-unknown" / "release" / f"{WASM_NAME}.wasm"
    if not wasm_in.exists():
        fail(f"missing {wasm_in}; run cargo build first")
    out_js_dir = BUILD_DIR / "wasm"
    out_js_dir.mkdir(parents=True, exist_ok=True)
    run(
        [
            wasm_bindgen,
            "--target",
            "no-modules",
            "--out-dir",
            str(out_js_dir),
            "--out-name",
            WASM_NAME,
            str(wasm_in),
        ]
    )
    glue = (out_js_dir / f"{WASM_NAME}.js").read_text(encoding="utf-8")
    wasm_bytes = (out_js_dir / f"{WASM_NAME}_bg.wasm").read_bytes()
    b64 = base64.b64encode(wasm_bytes).decode("ascii")

    shell, _worker = strip_v4_scripts(html)
    shell = replace_banner(shell)
    shell = shell.replace(
        "<title>ClassWiz Offline Emulator v4</title>",
        "<title>ClassWiz Offline Emulator v5</title>",
    )
    if "</title>" not in shell or "ClassWiz Offline Emulator v5" not in shell:
        fail("could not retitle the v4 shell")

    body_end = shell.rindex("</body>")
    parts = [
        shell[:body_end],
        '\n<script id="wasm-b64" type="text/plain">',
        b64,
        "</script>\n<script>\n",
        glue,
        "</script>",
        BOOT_SCRIPT,
        shell[body_end:],
    ]
    out_path = pathlib.Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("".join(parts), encoding="utf-8")
    size = out_path.stat().st_size
    print(f"built {out_path} ({size} bytes; wasm {len(wasm_bytes)} bytes)")


if __name__ == "__main__":
    main()
