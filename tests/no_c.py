#!/usr/bin/env python3
"""Checks that nothing compiled from C, C++ or assembly files is linked into Cairn.

Rust's ready-made support library has some C in it, so having no C in the source
isn't enough. This asks the linker what it used."""
import os, re, subprocess, sys
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(ROOT)
bad = []
for folder, folders, files in os.walk("."):
    folders[:] = [f for f in folders if f not in ("target", ".git", "esp")]
    bad += [f"{folder}/{f}" for f in files if re.search(r"\.(c|cc|cpp|cxx|h|hpp|s|S|asm|o|a)$|^build\.rs$", f)]
env = dict(os.environ, CARGO_TARGET_DIR=f"{ROOT}/target/no_c")
def linked(package, target, flag):
    subprocess.run(["cargo", "clean", "-q", "--release", "--target", target, "-p", package], env=env, check=True)
    out = subprocess.run(["cargo", "rustc", "--release", "--target", target, "-p", package, "--", "-C", f"link-arg={flag}"],
                         env=env, capture_output=True, text=True)
    if out.returncode: sys.exit(out.stderr)
    return set(re.findall(r"[\w.\-]+\.(?:o|obj)\b", out.stdout + out.stderr))
apps = sorted(os.listdir("apps"))
subprocess.run(["./build.sh"], check=True, capture_output=True) # the kernel includes the apps
for package, target, flag in [(a, "x86_64-unknown-none", "--trace") for a in apps] + [("kernel", "x86_64-unknown-uefi", "/verbose")]:
    parts = linked(package, target, flag)
    if not parts: sys.exit(f"the linker didn't say what it used for {package}")
    # Rust's compiler names all of its own output this way.
    bad += [f"{package}: {p}" for p in parts if not p.endswith((".rcgu.o", "symbols.o"))]
    print(f"ok    {package}: {len(parts)} parts, all from Rust" if not any(b.startswith(package + ":") for b in bad) else f"FAIL  {package}")
print("\n".join(bad) if bad else "no C or C++ in Cairn")
sys.exit(bool(bad))
