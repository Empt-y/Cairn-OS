#!/usr/bin/env python3
"""Checks the rules and the running system. Prints a line per check; fails if any does."""
import os, re, subprocess, sys, time
from drive import VM, HERE
ROOT, failed = os.path.dirname(HERE), 0

def check(name, ok, detail=""):
    global failed
    failed += not ok
    print(("ok    " if ok else "FAIL  ") + name + ("" if ok else f"\n      got {str(detail)[-400:]!r}"), flush=True)

# The rules in docs/DESIGN.md that can be checked by reading the source.
ALLOWED = {"hal", "heap", "rt", "breakout"}
for folder in ["abi", "heap", "hal", "kernel", "rt"] + [f"apps/{a}" for a in sorted(os.listdir(f"{ROOT}/apps"))]:
    toml = open(f"{ROOT}/{folder}/Cargo.toml").read()
    name = folder.split("/")[-1]
    if name not in ALLOWED:
        source = "".join(open(os.path.join(d, f)).read() for d, _, fs in os.walk(f"{ROOT}/{folder}/src") for f in fs)
        check(f"{name} forbids unsafe code", "[lints]\nworkspace = true" in toml and not re.search(r"\bunsafe\s*(\{|fn|impl|extern)", source))
check("unsafe code is forbidden by default", 'unsafe_code = "forbid"' in open(f"{ROOT}/Cargo.toml").read())
lock = open(f"{ROOT}/Cargo.lock").read()
check("no third-party crates", "source =" not in lock, lock)

vm = VM()
def numbers():
    "Free memory: (KB of pages, bytes in the kernel's heap)."
    m = re.search(r"Exactly: (\d+) KB, and (\d+) bytes", vm.run("status")); return m and (int(m[1]), int(m[2]))

check("boots to a prompt", "is ready" in vm.banner and vm.banner.endswith("> "), vm.banner)
check("an app gets only what it is given", "permission to: show text." in vm.run("hello"))
check("a permission is asked for, and can be refused", "wasn't given the clock" in vm.run("clock", "n"))
check("a permission can be granted", re.search(r"\d+ \w+ 20\d\d, \d\d:\d\d:\d\d", vm.run("clock", "y")))
check("a mistyped name gets a suggestion", "Did you mean hello?" in vm.run("hllo"))

for _ in range(3): vm.run("hello"); vm.run("breakout read")
before = numbers()
attacks = {"read": "isn't its own", "write": "may not change", "code": "may not change", "data": "isn't a program",
           "stack": "may not change", "null": "isn't its own", "port": "control the computer", "halt": "control the computer",
           "sse": "instruction that isn't allowed", "memory": "because of a problem"}
for attack, reason in attacks.items():
    out = vm.run(f"breakout {attack}", limit=40)
    check(f"attack '{attack}' ends that app only", reason in out and "Still here" not in out, out)
out = vm.run("breakout slots"); check("attack 'slots' gets nothing", "\n0 of them worked" in "\n" + out, out)
out = vm.run("breakout pointer"); check("attack 'pointer' fools nothing", "fooled 0 times" in out, out)

out = vm.run("start busy"); vm.run("start busy")
start = time.time(); out = vm.run("hello"); took = time.time() - start
check("other apps run while two hog the processor", "Hello!" in out and took < 5, (took, out))
time.sleep(2); out = vm.run("status")
used = [float(x) for x in re.findall(r"busy .*?(\d+\.\d) s", out)]
check("processor time is shared fairly", len(used) == 2 and min(used) > .5 and abs(used[0] - used[1]) < .5, out)
vm.run("stop busy"); check("a background app can be stopped", "was stopped" in vm.run("stop busy") and "busy" not in vm.run("status"))
vm.send("busy\r"); time.sleep(1); vm.send("\x03"); check("Ctrl+C stops an app that never listens", "busy was stopped" in vm.until())
vm.send("guess\r"); vm.until(r"guess: $"); vm.send("50\r"); out = vm.until(r"guess: $|guesses?\."); vm.send("\x03"); vm.until()
check("an app can use the keyboard", re.search("Higher|Lower|That's it", out), out)

def fill():
    "Start background apps until there is no room, then stop them all."
    for i in range(80):
        out = vm.run("start busy")
        if "room" in out: break
    answers = "running" in vm.run("status", limit=40)
    for _ in range(i): vm.run("stop busy", limit=40)
    return i, out, answers
i, out, answers = fill()
check("there is a limit on containers", 20 < i < 32 and "There isn't room" in out, (i, out))
check("the prompt still answers at the limit", answers)
# The first round leaves the kernel's lists with spare room. A second must add nothing.
middle = numbers(); fill(); after = numbers()
check("every page comes back", before and after and before[0] == middle[0] == after[0], (before, middle, after))
check("the kernel's own memory doesn't grow", middle[1] == after[1], (middle, after))

vm.run("clear"); vm.keys("h", "e", "l", "l", "o", "ret"); check("a real keyboard works", "Hello!" in vm.until())
if len(sys.argv) > 1: vm.run("clear"); vm.run("hello"); vm.run("clock"); vm.run("breakout read"); vm.run("status"); vm.picture(sys.argv[1])
vm.send("off\r"); time.sleep(3); check("turns the computer off", vm.process.poll() == 0, vm.process.poll()); vm.close()

for memory, cpu in ((96, "qemu64"), (4096, "max")):
    vm = VM(memory=memory, cpu=cpu)
    check(f"runs with {memory} MB on '{cpu}'", "Hello!" in vm.run("hello") and "isn't its own" in vm.run("breakout read")); vm.close()
print(f"{failed} failed" if failed else "all passed")
sys.exit(failed > 0)
