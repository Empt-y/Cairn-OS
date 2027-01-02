#!/usr/bin/env python3
"""Checks the rules and the running system. Prints a line per check; fails if any does.

    run.py              everything
    run.py rogue rules  only these parts, for while you work on one

Each part has a computer of its own, and they run at the same time."""
import atexit, mmap, multiprocessing, os, random, re, struct, subprocess, sys, tempfile, threading, time, traceback
from drive import AMD, VM, HERE
# A process for each part. Threads of one Python take turns, and then the one that reads what a machine sends comes too late.
START = multiprocessing.get_context("fork")
ROOT, PARTS, printing = os.path.dirname(HERE), {}, START.Lock()
failed = 0

def say(text):
    with printing: print(text, flush=True)
def check(name, ok, detail=""):
    global failed
    with printing: failed += not ok
    say(("ok    " if ok else "FAIL  ") + name + ("" if ok else f"\n      got {str(detail)[-400:]!r}"))
def part(f): PARTS[f.__name__] = f; return f
def numbers(vm):
    "Free memory: (KB of pages, bytes in the kernel's heap)."
    m = re.search(r"Exactly: (\d+) KB, and (\d+) bytes", vm.run("status")); return m and (int(m[1]), int(m[2]))

@part
def rules():
    "What can be checked of docs/DESIGN.md by reading the source."
    allowed = {"hal", "heap", "rt", "breakout"}
    for folder in ["abi", "blocks", "elf", "filing", "finish", "font", "heap", "hal", "kernel", "lines", "permits", "rt", "terminal", "text", "editor", "disks", "usb", "zstd"] + [f"apps/{a}" for a in sorted(os.listdir(f"{ROOT}/apps"))]:
        toml = open(f"{ROOT}/{folder}/Cargo.toml").read()
        name = folder.split("/")[-1]
        if name not in allowed:
            source = "".join(open(os.path.join(d, f)).read() for d, _, fs in os.walk(f"{ROOT}/{folder}/src") for f in fs)
            check(f"{name} forbids unsafe code", "[lints]\nworkspace = true" in toml and not re.search(r"\bunsafe\s*(\{|fn|impl|extern)", source))
    check("unsafe code is forbidden by default", 'unsafe_code = "forbid"' in open(f"{ROOT}/Cargo.toml").read())
    lock = open(f"{ROOT}/Cargo.lock").read()
    check("no third-party crates", "source =" not in lock, lock)

def crate(name):
    run = subprocess.run(["cargo", "test", "-q", "-p", name], cwd=ROOT, capture_output=True, text=True)
    check(f"{name} passes its own tests", run.returncode == 0, run.stdout + run.stderr)
@part
def elf(): crate("elf")
@part
def filing(): crate("filing")
@part
def finish(): crate("finish")
@part
def font(): crate("font")
@part
def heap(): crate("heap")
@part
def lines(): crate("lines")
@part
def permits(): crate("permits")
@part
def text(): crate("text")
@part
def terminal(): crate("terminal")
@part
def editor(): crate("editor")
@part
def usb(): crate("usb")
@part
def zstd(): crate("zstd")

@part
def shared():
    "Memory shared with a device: whoever uses it without copying it first, or looks twice, gets no program."
    with tempfile.TemporaryDirectory() as d:
        os.mkdir(f"{d}/src")
        open(f"{d}/Cargo.toml", "w").write(f'[package]\nname = "attempt"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\nrt = {{ path = "{ROOT}/rt" }}\n[workspace]\n')
        def attempt(name, body, error=None):
            "`error` is the one that the compiler must give, so that a typing mistake here doesn't pass for a refusal."
            open(f"{d}/src/lib.rs", "w").write("#![no_std]\n#![forbid(unsafe_code)]\nuse rt::*;\npub fn attempt(mut shared: Shared, out: &mut [u8]) {\n" + body + "\n}\n")
            run = subprocess.run(["cargo", "check", "-q", "--offline", "--target", "x86_64-unknown-none"], cwd=d, capture_output=True, text=True,
                                 env=dict(os.environ, CARGO_TARGET_DIR=f"{ROOT}/target/shared"))
            found = set(re.findall(r"error\[(E\d+)\]", run.stderr))
            check(name, run.returncode == 0 if error is None else run.returncode != 0 and found == {error}, run.stderr)
        answer = "let Ok(answer) = shared.hand_over().check(0, [1]) else { return };\n"
        attempt("what a device wrote can be copied", "shared.write(0, &[0]);\n" + answer + "let mut shared = answer.take([(0, out)]); shared.write(0, &[0]);")
        attempt("and not read before it has answered", "shared.copy(0, out);", "E0624")
        attempt("nor while it is at work", "shared.hand_over().take([(0, out)]);", "E0599")
        attempt("nor twice", answer + "answer.take([(0, &mut *out)]); answer.take([(0, out)]);", "E0382")
        attempt("nor used where it is", answer + "let _ = answer.0;", "E0616")
        attempt("nor its place be found out", "let _ = shared.base;", "E0616")
        attempt("nothing is written there while the device is at work", "let _waiting = shared.hand_over(); shared.write(0, &[0]);", "E0382")

@part
def apps():
    vm = VM()
    out = vm.run("drive", "y"); check("no drive is explained", "no disk drive" in out, out); vm.run("stop disk", "y")
    check("boots to a prompt", "is ready" in vm.banner and vm.banner.endswith("> "), vm.banner)
    check("an app gets only what it is given", "permission to: show text." in vm.run("hello"))
    check("a permission is asked for, and can be refused", "wasn't given the clock" in vm.run("clock", "n"))
    check("a permission can be granted", re.search(r"\d+ \w+ 20\d\d, \d\d:\d\d:\d\d", vm.run("clock", "y")))
    check("a mistyped name gets a suggestion", "Did you mean hello?" in vm.run("hllo"))
    vm.send("busy\r"); time.sleep(1); vm.send("\x03"); check("Ctrl+C stops an app that never listens", "busy was stopped" in vm.until())
    vm.send("guess\r"); vm.until(r"guess: $"); vm.send("50\r"); out = vm.until(r"guess: $|guesses?\."); vm.send("\x03"); vm.until()
    check("an app can use the keyboard", re.search("Higher|Lower|That's it", out), out)
    vm.run("clear"); vm.keys("h", "e", "l", "l", "o", "ret"); check("a real keyboard works", "Hello!" in vm.until())
    if picture := os.environ.get("PICTURE"):
        for line in ("clear", "hello", "clock", "status"): vm.run(line)
        vm.picture(picture)
    vm.send("off\r"); time.sleep(3); check("turns the computer off", vm.process.poll() == 0, vm.process.poll()); vm.close()

@part
def edit():
    vm = VM(); vm.run("hello")
    def shows(name, pattern): check(name, *vm.shows(pattern))
    vm.send("edit\r"); shows("the editor shows its text", r"\AThis is a practice text\.$")
    vm.send("Hi!"); shows("what is typed is on the screen", r"\AHi!This is a practice text\.$[\s\S]*^Line 1 Col 4  changed")
    vm.keys("down", "end", "x", "home", "delete"); shows("the keys of a real keyboard work", r"^othing you change here is kept\.x$[\s\S]*^Line 2 Col 1 ")
    vm.send("\x11"); shows("it asks before changes are lost", r"^Leave\? Your changes are not kept\. y/n")
    vm.send("n"); shows("and goes on after a no", r"\AHi!This[\s\S]*^Line 2 Col 1  changed")
    vm.send("\x11"); vm.shows("^Leave"); vm.send("y"); out = vm.until(); check("it leaves after a yes", "Nothing was kept" in out, out[-300:])
    found, now = vm.shows(r"^>$"); check("and takes its text off the screen", found and "practice text" not in now, now)
    vm.send("edit\r"); vm.shows(r"\AThis is"); vm.send("\x03"); vm.until(); check("Ctrl+C ends it, and the shell goes on", "Hello!" in vm.run("hello"))
    found, now = vm.shows(r"Hello!"); check("in plain letters again", found and "practice text" not in now, now); vm.close()

@part
def saving():
    "What `edit` saves is there afterwards. The files are the samples, which only have memory."
    vm = VM()
    def shows(name, pattern): check(name, *vm.shows(pattern))
    def leave(answer=""): vm.send("\x11"); answer and vm.shows(r"^Leave without") and vm.send(answer); return vm.until(r"> $")
    vm.send("edit Letters/hello.txt\r"); shows("edit opens the file that was named", r"\ADear reader,$[\s\S]*^Ctrl\+S save")
    vm.send("Hi! "); vm.shows(r"\AHi! Dear"); vm.send("\x13"); shows("Ctrl+S saves it", r"\AHi! Dear reader,$[\s\S]*^Saved\.$[\s\S]*^Line 1 Col 5  not changed")
    out = leave(); check("leaving says what became of it, and how long it lasts", "Your changes are saved." in out and "gone when Cairn restarts" in out, out)
    out = vm.run("show Letters/hello.txt"); check("another app sees what was saved", "Hi! Dear reader," in out and "Yours," in out, out)
    check("and so does its size", "107 bytes" in vm.run("about Letters/hello.txt"), vm.run("about Letters/hello.txt"))
    vm.send("edit Letters/hello.txt\r"); shows("it is there when the file is opened again", r"\AHi! Dear reader,$")
    vm.keys("x", "ctrl-s"); shows("a real keyboard can save too", r"\AxHi! Dear[\s\S]*^Saved\.$")
    vm.send("y"); vm.shows(r"\AxyHi!"); out = leave("y"); check("what wasn't saved is said to be lost", "last changes were not saved" in out, out)
    out = vm.run("show Letters/hello.txt"); check("and only that", "xHi! Dear" in out and "xyHi" not in out, out)
    vm.send("edit Letters/long.txt\r"); vm.shows(r"\A00001 is"); vm.send("# \x13"); vm.shows("^Saved"); leave(); out = vm.run("about Letters/long.txt")
    check("a long file is saved whole", "(12002 bytes)" in out, out)
    for command, text in {"edit Photos": "is a folder", "edit Odd/broken.txt": "damaged", "edit Photos/my dog.jpg": "larger than this version", "start edit Welcome.txt": "needs the keyboard"}.items():
        out = vm.run(command); check(f"'{command}' is explained", re.search(text, out), out)
    # New files, and other names.
    vm.send("edit Letters/new.txt\r"); shows("a name that nothing has opens a new file", r"^This file is new\. Ctrl\+S makes it\.$[\s\S]*^Line 1 Col 1  new file")
    out = leave(); check("which isn't there before it is saved", "there is no new file" in out and "There is no new.txt" in vm.run("show Letters/new.txt"), out)
    vm.send("edit Letters/new.txt\r"); vm.shows("^This file is new"); vm.send("Fresh\x13"); shows("Ctrl+S makes it", r"\AFresh$[\s\S]*^Saved\.$"); vm.send("!\x13"); vm.shows(r"\AFresh!$[\s\S]*^Saved\.$"); leave()
    out = vm.run("files Letters"); check("then it is in its folder", "new.txt" in out, out)
    out = vm.run("show Letters/new.txt"); check("with what was saved", "Fresh!" in out, out)
    vm.send("edit Letters/new.txt\r"); vm.shows(r"\AFresh!"); vm.send("More \x0e"); shows("Ctrl+N asks for another name", r"^New name: *$[\s\S]*^Same folder\. Enter saves\.")
    vm.send("hello.txt\r"); shows("a name that is taken is refused", r"\AMore Fresh!$[\s\S]*^Not saved\. That name is taken\.$")
    vm.send("\x0e\x7f\x7f\x7f\x7f2.txt\r"); shows("and can be changed", r"^Saved under the new name\.$"); vm.send("x\x13"); vm.shows(r"\AMore xFresh![\s\S]*^Saved\.$"); leave()
    out = vm.run("show Letters/new.txt") + vm.run("show Letters/hello2.txt") + vm.run("show Letters/hello.txt")
    check("then each file has its own text", re.match(r"Fresh!\s*More xFresh!\s*xHi! Dear reader", out), out)
    out = vm.run("edit Letters/helo.txt", "n"); check("a name that is nearly another gets a question", re.search("but there is .*Letters/hello.txt.*Make a new file called .*helo.txt", out) and "no" in out, out)
    for command, text in {"edit Letters/what?.txt": "a new file can't have that name", "edit Leters/x.txt": "Did you mean .*Letters", "edit Odd/torn/x.txt": "part of that folder can't be read", "edit Letters\\x.txt": "Did you mean .*Letters/x.txt", "show Letters/helo.txt": "Did you mean .*Letters/hello.txt"}.items():
        out = vm.run(command); check(f"'{command}' makes nothing", re.search(text, out), out)
    out = vm.run("stop desk", "n"); check("nobody loses it without being told", "saved in the examples is gone" in out and "was stopped" not in out, out)
    vm.run("stop desk", "y"); out = vm.run("show Letters/hello.txt"); check("then the first text is back", "Dear reader," in out and "Hi!" not in out, out)
    vm.send("edit Letters/hello.txt\r"); vm.shows(r"\ADear"); vm.send("A\x13"); shows("and saving works again", r"\AADear[\s\S]*^Saved\.$"); leave()
    vm.crash("desk"); out = vm.run("show Letters/hello.txt")
    check("if the desk crashes, the shell says what is lost", "desk had stopped, so I'm starting it again" in out and "saved in the examples is gone" in out and "Dear reader," in out and "ADear" not in out, out)
    out = vm.run("status"); check("and the reader is a new one too", out.count("desk") == 1 and out.count("samples") == 1, out)
    vm.send("edit Letters/hello.txt\r"); vm.shows(r"\ADear"); vm.send("B\x13"); shows("and saving works after that", r"\ABDear[\s\S]*^Saved\.$"); leave()
    out = vm.run("snoop-change Welcome.txt"); check("an app that takes 'change' can do no more with Welcome.txt", "no more than I was given" in out and "failed" not in out, out)
    # Each of these leaves a text that was begun and never saved. None may stay behind.
    rounds = []
    for _ in range(3):
        for _ in range(8): vm.run("snoop-change Welcome.txt")
        rounds.append(numbers(vm))
    check("and leaves nothing behind", rounds[1] and rounds[1] == rounds[2], rounds)
    check("the file is as it was, and there is no new one", "Welcome to Cairn!" in vm.run("show Welcome.txt") and "snoop" not in vm.run("files")); vm.close()

@part
def naming():
    "Folders are made, and files and folders get other names or are deleted: the one that was named, and nothing else."
    vm = VM()
    def has(folder): return re.findall(r"^ *(?:folder|link|\d\S* \w+)  (.*)$", re.sub(r"\x1b?[\x10-\x14]", "", vm.run(f"files {folder}")).replace("\r", ""), re.M)
    def said(name, command, pattern, answer="", folder=None, holds=None):
        out = vm.run(command, answer); check(name, re.search(pattern, out), out)
        if holds is not None: got = has(folder); check("and the folder is as it should be", got == holds, got)
    photos = ["best", "cat.jpg", "my dog.jpg"]; check("the examples are there", has("Photos") == photos, has("Photos"))
    said("a folder is made", "newfolder Photos/Summer", "folder .*Photos/Summer.* is there now", "", "Photos", ["Summer"] + photos)
    said("but not twice", "newfolder Photos/Summer", "something called .*Photos/Summer.* already", "", "Photos", ["Summer"] + photos)
    vm.send("edit Photos/Summer/plan.txt\r"); vm.shows("^This file is new"); vm.send("Swim\x13"); check("a file can be made in it", *vm.shows(r"^Saved\.$")); vm.send("\x11"); vm.until()
    for folder in ("Photos", "Photos/Summer", "Photos/Summer/"): said(f"a folder with something in it isn't deleted ({folder})", f"delete {folder}", "only an empty folder can be deleted")
    said("a file gets another name", "rename Photos/Summer/plan.txt", "is called .*lake.txt.* now", "lake.txt\r", "Photos/Summer", ["lake.txt"])
    said("so does a folder with all that is in it", "rename Photos/Summer", "is called .*July.* now", "July\r", "Photos/July", ["lake.txt"])
    out = vm.run("show Photos/July/lake.txt"); check("and the text is the same", "Swim" in out, out)
    said("a name that can't be had gets another question", "rename Photos/my dog.jpg", r"called .*cat.jpg.* already[\s\S]*can't move[\s\S]*can't have that name[\s\S]*is called .*our dog.jpg.* now", "cat.jpg\ra/b\rw?\rour dog.jpg\r", "Photos", ["July", "best", "cat.jpg", "our dog.jpg"])
    said("Enter alone changes nothing", "rename Photos/cat.jpg", "Nothing was changed", "\r", "Photos", ["July", "best", "cat.jpg", "our dog.jpg"])
    said("nothing is deleted without a yes", "delete Photos/cat.jpg", "can't be brought back", "n", "Photos", ["July", "best", "cat.jpg", "our dog.jpg"])
    said("a file is deleted after one", "delete Photos/cat.jpg", "Photos/cat.jpg is deleted", "y", "Photos", ["July", "best", "our dog.jpg"])
    said("a link goes, and not what it leads to", "delete Photos/best", "what it leads to stays[\\s\\S]*is deleted", "y", "Photos", ["July", "our dog.jpg"])
    said("what was deleted is gone", "show Photos/cat.jpg", "There is no cat.jpg")
    vm.run("delete Photos/July/lake.txt", "y"); said("a folder can go once it is empty", "delete Photos/July", "It is an empty folder[\\s\\S]*is deleted", "y", "Photos", ["our dog.jpg"])
    for command, pattern in {"newfolder": "what the folder is to be called", "newfolder /": "what the folder is to be called", "rename": "which file or folder", "rename /": "which file or folder", "delete": "which file or folder", "delete /": "which file or folder", "delete nothing": "There is no .*nothing",
                             "newfolder a?b": "a new folder can't have that name", "newfolder Phot/x": "There is no .*Phot", "newfolder Odd/torn/x": "can't be read", "start rename Welcome.txt": "needs the keyboard", "newfolder ../x": "whole path from the top"}.items():
        said(f"'{command}' is explained", command, pattern)
    said("a name that is nearly another gets a question", "newfolder Photo", "but there is .*Photos.*Make a new folder called .*Photo", "n"); before = has("")
    for name, path, answer in (("newfolder", "Zed", ""), ("rename", "Welcome.txt", ""), ("delete", "Welcome.txt", "y"), ("delete", "Photos/our dog.jpg", "y")):
        out = vm.run(f"snoop-{name} {path}", answer); check(f"an app that takes '{name}' can do no more with {path}", "no more than I was given" in out and "failed" not in out, out)
    rounds = []
    for _ in range(3):
        for _ in range(4): vm.run("snoop-newfolder Zed"); vm.run("snoop-rename Welcome.txt"); vm.run("snoop-delete Welcome.txt", "y")
        rounds.append(numbers(vm))
    check("they leave nothing behind", rounds[1] and rounds[1] == rounds[2] and has("") == before and "Zed" not in before, (rounds, before))
    vm.run("newfolder Later"); vm.crash("desk"); out = vm.run("newfolder Later"); check("after a crash of the desk, it can be done again", "is there now" in out, out); vm.close()

@part
def services():
    vm = VM()
    out = vm.run("note", "n"); check("a service can be refused", "wasn't allowed" in out and "notebook" not in vm.run("status"), out)
    check("an app can use a service", "Noted." in vm.run("note Buy milk", "y") and "Noted." in vm.run("note Call Mum"))
    out = vm.run("note"); check("the service remembers between runs", re.search(r"1 +Buy milk\n +2 +Call Mum", out), out)
    out = vm.run("status"); check("the service has a container of its own", re.search(r"notebook +waiting for work", out), out)
    out = vm.run("note remove 1"); check("a note can be removed", "Removed: Buy milk" in out and re.search(r"1 +Call Mum", vm.run("note")), out)
    out = vm.run("note remove 9"); check("a mistake is explained", "no such note" in out, out)
    out = vm.run("note " + "x" * 190); check("a long note works", "Noted" in out and "x" * 50 in vm.run("note"), out)
    out = vm.run("pest", "y", limit=60); check("a badly behaved client does no harm", "coped with everything" in out, out)
    check("notes survive it", re.search(r"1 +Call Mum\n +2 +x+$", vm.run("note").replace("\nxxx", "xxx")), vm.run("note"))
    out = vm.run("breakout lines", "y"); check("attack 'lines' fools nothing", "fooled 0 times" in out, out)
    check("the service still answers", re.search(r"1 +Call Mum", vm.run("note")))
    out = vm.run("stop notebook", "y"); check("a service can be stopped", "notebook was stopped" in out, out)
    check("and starts again, empty", "You have no notes" in vm.run("note")); vm.close()

@part
def crashes():
    "A service that crashes is started again the next time that it's needed."
    vm = VM(); vm.run("note Buy milk", "y"); out = vm.run("note"); check("a service works before it crashes", "Buy milk" in out, out)
    for again in ("", " again"):
        vm.crash("notebook"); out = vm.run("note")
        check(f"a service that crashed is started{again}, and the shell says so", "notebook had stopped, so I'm starting it again" in out and "What it held in memory is gone" in out, out)
        check("it starts empty", "You have no notes" in out and "Buy milk" not in out, out)
        out = vm.run("note Call Mum"); check("it works as before, and nothing more is said", out == "Noted.", out)
        out = vm.run("note"); check("and remembers between runs", re.search(r"1 +Call Mum$", out) and "had stopped" not in out, out)
        out = vm.run("status"); check("there is one of it", len(re.findall(r"notebook +waiting for work", out)) == 1 and out.count("notebook") == 1, out)
    check("nothing else was affected", "Hello!" in vm.run("hello")); vm.close()

@part
def attacks():
    vm = VM(); vm.run("breakout read", "y")
    ends = {"read": "isn't its own", "write": "may not change", "code": "may not change", "data": "isn't a program",
            "stack": "may not change", "null": "isn't its own", "port": "control the computer", "halt": "control the computer",
            "sse": "instruction that isn't allowed", "syscall": "instruction that isn't allowed",
            "sysenter": "was stopped because it", "edition": "another edition", "memory": "because of a problem"}
    for attack, reason in ends.items():
        out = vm.run(f"breakout {attack}", limit=40)
        check(f"attack '{attack}' ends that app only", reason in out and "Still here" not in out, out)
    out = vm.run("breakout slots"); check("attack 'slots' gets nothing", "\n0 of them worked" in "\n" + out, out)
    out = vm.run("breakout pointer"); check("attack 'pointer' fools nothing", "fooled 0 times" in out, out)
    out = vm.run("breakout rows"); check("attack 'rows' draws nothing it may not", "fooled 0 times" in out and "drew 0 of them" in out and "Mine: true" in out, out)
    vm.run("breakout leftovers"); out = vm.run("breakout leftovers")
    check("an app finds nothing in the processor from the one before", "I found [0, 0, 0, 0]" in out, out); vm.close()
    vm = VM(syscall=True); out = vm.run("breakout syscall", "y")
    check("an app can't use `syscall`, even if the firmware left it on", "isn't allowed" in out and "Hello!" in vm.run("hello"), out); vm.close()

@part
def family():
    vm = VM(); vm.run("family", "y"); before = numbers(vm); out = vm.run("family", limit=60)
    check("apps can't cheat each other", "16 of 16 cheats were caught" in out, out)
    after = numbers(vm); check("and leave nothing behind", before == after, (before, after)); vm.close()

@part
def turns():
    vm = VM(); vm.run("breakout read", "y"); vm.run("start busy")
    out = vm.run("breakout speed", limit=60); m = re.search(r"took (\d+) cycles", out)
    check("a question to a service is quick beside a busy app", m and int(m[1]) < 500_000, out)
    out = vm.run("breakout turns", limit=30); m = re.search(r"I got (\d+)%", out)
    check("an app that stops just before each tick gets no more than its share", m and int(m[1]) < 60, out)
    vm.run("stop busy"); vm.run("start breakout hide"); time.sleep(3)
    m = re.search(r"breakout .*?(\d+\.\d) s", vm.run("status")); check("an app can't hide the time it uses", m and float(m[1]) > 1, m and m[1])
    vm.run("stop breakout"); vm.close()

@part
def crowds():
    vm = VM(); vm.run("breakout read", "y")
    def share():
        "How much time is left for an app that works. A busy PC can only make it less, so the best of three counts."
        most = 0
        for _ in range(3):
            # The app in the background goes on printing after the prompt.
            m = re.search(r"I got (\d+)%", vm.run("breakout share", limit=30, pattern=r"Still here\.\s*> ")); most = max(most, int(m[1]) if m else 0)
            if most > 38: break
        return most
    vm.run("start breakout flood"); most = share(); check("an app that fills the screen gets no more than its share", most > 38, most)
    vm.run("stop breakout"); vm.run("start family crowd", "y"); time.sleep(1)
    out = vm.run("status"); check("one app can't take every place", out.count("cousin") == 15, out)
    check("others still start beside it", "Hello!" in vm.run("hello"))
    most = share(); check("nor does a crowd get more time than one app", most > 38, most); vm.run("stop family"); vm.close()

@part
def interrupt():
    vm = VM()
    for _ in range(5): vm.run("start busy")
    ignored = []
    for delay in range(0, 120, 8):
        vm.send("busy\r"); time.sleep(delay / 1000); vm.send("\x03")
        if "<TIMEOUT>" in vm.until(limit=4): ignored.append(delay); vm.send("\x03"); vm.until(limit=8)
    out = vm.run("status"); check("Ctrl+C works even while the prompt is still busy", not ignored and len(re.findall(r"busy ", out)) == 5, (ignored, out)); vm.close()

@part
def memory():
    vm = VM(); vm.run("start busy asleep"); vm.run("start busy asleep")
    free, kernel = numbers(vm); vm.run("start busy hoarding"); time.sleep(1); free2, kernel2 = numbers(vm)
    check("an app that takes all it can get stays within 4 MB", 3500 < free - free2 <= 4096 + 4, free - free2)
    check("and costs the kernel next to nothing of its own", kernel - kernel2 < 2000, kernel - kernel2)
    check("the kernel has plenty left", kernel2 > 3 << 20, kernel2)
    def pages():
        "What the processor's map has now: (address, flags) for each page. X means that it can't be run."
        text = vm.ask("info tlb"); return [(int(a, 16), flags) for a, flags in re.findall(r"([0-9a-f]{16}): [0-9a-f]{16} (\S{9})", text)]
    own = pages(); check("the kernel runs on a map of its own", len(own) > 100, len(own))
    both = [hex(a) for a, f in own if "W" in f and "X" not in f]
    check("nothing of the kernel is both writable and executable", not both, both[:20])
    # The clock interrupts the app now and then, and the kernel's map is the right one then. So look while the app itself runs.
    vm.run("start busy"); time.sleep(.5); app = []
    for _ in range(20):
        vm.command("stop"); running = "CPL=3" in vm.ask("info registers"); app = pages() if running else []; vm.command("cont")
        if running: break
    kernels = [(hex(a), f) for a, f in app if "U" not in f]
    check("an app's map has only the way into the kernel", 0 < len(kernels) <= 4 and len(app) > 20, (len(app), kernels[:20]))
    vm.close()

@part
def limits():
    vm = VM(); vm.run("pest", "y", limit=60)
    vm.run("start busy"); vm.run("start busy")
    start = time.time(); out = vm.run("hello"); took = time.time() - start
    check("other apps run while two hog the processor", "Hello!" in out and took < 5, (took, out))
    def busy_time(): return [float(x) for x in re.findall(r"busy .*?(\d+\.\d) s", vm.run("status"))]
    first = busy_time(); time.sleep(5); second = busy_time()
    gained = [b - a for a, b in zip(first, second)]
    check("processor time is shared fairly", len(gained) == 2 and min(gained) > 1 and abs(gained[0] - gained[1]) < .4, gained)
    vm.run("stop busy"); check("a background app can be stopped", "was stopped" in vm.run("stop busy") and "busy" not in vm.run("status"))
    def fill():
        "Start background apps until there is no room, then stop them all."
        for i in range(80):
            out = vm.run("start busy asleep")
            if "room" in out: break
        answers = "running" in vm.run("status", limit=40)
        for _ in range(i): vm.run("stop busy", limit=40)
        return i, out, answers
    before = numbers(vm); i, out, answers = fill()
    check("there is a limit on containers", 50 < i < 64 and "There isn't room" in out, (i, out))
    check("the prompt still answers at the limit", answers)
    vm.run("pest", limit=60)
    # The first round leaves the kernel's lists with spare room. A second must add nothing.
    middle = numbers(vm); fill(); vm.run("pest", limit=60); after = numbers(vm)
    check("every page comes back", before and after and before[0] == middle[0] == after[0], (before, middle, after))
    check("the kernel's own memory doesn't grow", middle[1] == after[1], (middle, after)); vm.close()

def disk_image():
    "A disk full of random bytes, except for its first words: (file, bytes, checksum)."
    random.seed(1)
    data = b"This is block zero of the test disk.".ljust(4096, b"\0") + random.randbytes((2 << 20) - 4096)
    image = tempfile.NamedTemporaryFile(suffix=".img"); image.write(data); image.flush()
    total = 0xCBF29CE484222325
    for b in data: total = (total ^ b) * 0x100000001B3 % 2**64
    return image, data, f"{total:016x}"

@part
def files():
    "Naming a file is the permission to open it. The files are those of apps/samples."
    vm = VM(); out = vm.run("files")
    check("files are listed", re.search(r"3 folders, 1 file\n.*folder .*Letters.*\n.*Odd.*\n.*Photos.*\n.*Welcome.txt", out), out)
    check("examples are called examples", "not your disk" in out, out)
    out = vm.run("show Letters/hello.txt"); check("a text is shown", "Dear reader," in out and "yet: ??." in out and "file itself is fine" in out, out)
    check("with its accents", *vm.shows("Cairn can show these: ä, é, Ж and €\\. It can't show these yet: \\?\\?\\."))
    # The serial port gets the prompt before the screen has the last of it, so `shows` has to wait for that.
    vm.run("show Letters/wide.txt")
    wide = ["Ж" * 78, "Ж" * 22, " ".join(["слово"] * 13), " ".join(["слово"] * 7), "é   b"]
    check("long lines break between letters", *vm.shows(re.escape(vm.look("\n".join(wide)))))
    texts = f"{ROOT}/apps/samples/letters"
    for name in ("islenska.txt", "ellinika.txt", "ukrainska.txt"):
        out = vm.run(f"show Letters/Languages/{name}"); text = open(f"{texts}/{name}", encoding="utf-8").read()
        found, now = vm.shows(re.escape(vm.look("\n".join(text.rstrip().split("\n")[-9:]))))
        check(f"{name} is shown to its end", found and "file itself is fine" not in out, now)
    vm.send("show Letters/long.txt\r"); vm.until(r"q to stop$"); vm.send(" "); second = vm.until(r"q to stop$"); vm.send("q"); vm.until()
    check("a long one comes in pages", "00021 is" in second and "00040 is" in second and "00041" not in second, second)
    out = vm.run("about Photos/my dog.jpg"); check("a name can have spaces", "A file of 2.3 MB (2500000 bytes)" in out and "December 2026" in out, out)
    out = vm.run('about "Photos/my dog.jpg"'); check("and quotes around it", "2500000 bytes" in out, out)
    for command, text in {"show": "Say which file", "check": "For the whole disk", "show Photos": "To see what is in it", "files Welcome.txt": "is a file, not a folder", "show Photos/cat.jpg": "isn't a text",
                          "show Photos/best": "doesn't follow links", "about Photos/best": "leads to ../Letters/hello.txt", "show Photos/best/x": "is a link", "show Welcome.txt/x": "isn't a folder",
                          "files photos": "Did you mean .*Photos", "files nothing": "There is no nothing at the top", "show ../Welcome.txt": "whole path from the top", 'show "a" b': 'There is no "a" b at the top', "show Photos\\cat.jpg": "Did you mean .*Photos/cat.jpg", "files Odd/empty foldr": "Did you mean .*Odd/empty folder", "show 'Welcome.txt'": "don't need quotes",
                          "files Photos": "0 folders, 2 files, 1 link",
                          "show Odd/broken.txt": "damaged on the disk", "show Odd/hidden.txt": "It took a while to find this", "show Odd/empty.txt": "is empty", "files Odd/empty folder": "is empty", "start files": "needs the keyboard", "samples": "works for other apps"}.items():
        out = vm.run(command); check(f"'{command}' is explained", re.search(text, out), out)
    out = vm.run("files Odd/torn"); check("a folder is shown with what can be read of it", all(s in out for s in ("before.txt", "after.txt", "Part of this folder can't be read", "1 more has a name that Cairn can't use")), out)
    out = vm.run("show Odd/torn/after.txt"); check("and what comes after the gap can be opened", "After the gap" in out, out)
    out = vm.run("show Odd/torn/else.txt"); check("what may be in the gap isn't said to be missing", "part of that folder can't be read" in out and "There is no" not in out, out)
    out = vm.run("show Odd/torn/caf?.txt", "n"); check("where others may be missing, a name that isn't certain is only taken after a question", "there may be others that look like Odd/torn/caf?.txt" in out and "another one in the gap" not in out, out)
    check("and then it is", "There may be another one in the gap" in vm.run("show Odd/torn/caf?.txt", "y"))
    out = vm.run("show Odd/strange/letter.txt"); check("a name that Cairn can't use may be what was meant", "There is no letter.txt in Odd/strange. One thing there has a name that Cairn can't use" in out, out)
    out = vm.run("check Odd/torn"); check("and nobody says that all of it was read", "I read 3 files" in out and "part of this folder can't be read" in out and "Part of 1 folder can't be read" in out and "All of it can be read" not in out and "1 not read, because Cairn can't use the name" in out, out)
    vm.send("files Odd\r"); out = vm.until()
    check("one damaged file doesn't hide the others", re.search(r"damaged.*broken.txt", out) and "empty.txt" in out and "1 of them can't be read" in out, out)
    check("no name can clear the screen or fill it", "\x0c" not in out and "??all is lost" in out and "stop everything" not in out, out)
    out = vm.run("show Odd/caf?.txt"); check("names that look the same are told apart", "2 things" in out and "Odd/caf?.txt  #1" in re.sub(r"\x1b?[\x10-\x14]", "", out) and "accent" in vm.run("show Odd/caf?.txt  #2") and "question mark" in vm.run("show Odd/caf?.txt #1"), out)
    check("also by a space at the end", "space at the end" in vm.run("show Odd/space?"))
    vm.send("files Odd/many\r"); out = ""
    while "more" in (more := vm.until(r"q to stop$|\r\n> $")): out += more; vm.send(" ")
    out += more; check("a folder with many files is shown whole", all(f"entry {i}\x1b" in out or re.search(rf"entry {i}\D", out) for i in range(300)), out[-300:])
    out = vm.run("check Photos"); check("every byte is right", all(s in out for s in photos()), out)
    out = vm.run("check /", "n"); check("all files are only given after a question", "including all your files" in out and "I read" not in out, out)
    out = vm.run("check /", "y", limit=60); check("and each time", "including all your files" in out and "bottom.txt" in out, out[-600:])
    check("a folder that is in itself comes to an end", "than I go into" in out and "All of it can be read" not in out and "1 can't be read" in out and "Part of 1 folder can't be read" in out, out[-600:]); vm.close()

def photos():
    "Checksums of the pictures in apps/samples."
    for size in (150_000, 2_500_000):
        total = 0xCBF29CE484222325
        for i in range(size): total = (total ^ (i * 0x9E3779B97F4A7C15 % 2**64 >> 56)) * 0x100000001B3 % 2**64
        yield f"{total:016x}"

@part
def folders():
    "An app that was given a folder can't get at anything else, and what it was given ends with it."
    vm = VM(); out = vm.run("snoop Photos", "y"); check("an app finds no way out of its folder", "no way out" in out and "failed" not in out, out)
    out = vm.run("snoop Photos"); check("what it passed on is of no use after it", "of no use now" in out and "failed" not in out, out)
    for name, path in (("names", "Photos"), ("file", "Welcome.txt"), ("about", "Photos"), ("about", "Welcome.txt")):
        out = vm.run(f"snoop-{name} {path}"); check(f"an app that takes '{name}' can do no more with {path}", "no more than I was given" in out and "failed" not in out, out)
    vm.run("start snoop Photos"); time.sleep(1); out = vm.run("snoop Photos"); check("nor after it ran in the background", "of no use now" in out and "failed" not in out, out)
    # The first rounds leave lists with spare room. Another one must add nothing, not even a page.
    rounds = []
    for _ in range(3):
        for _ in range(8): out = vm.run("snoop Photos")
        rounds.append(numbers(vm))
    check("nothing is left behind, however often", "no way out" in out and rounds[1] and rounds[1] == rounds[2], (rounds, out))
    # Apps that have ended make room by themselves, and those that run don't cost anyone their files.
    for _ in range(70): out = vm.run("start hello")
    check("apps that ended in the background leave room", "There isn't room" not in out and "no way out" in vm.run("snoop Photos"), out)
    vm.run("start snoop Photos"); full = [vm.run("start busy asleep") for _ in range(62)][-1]; out = vm.run("files")
    check("without room, files say so and nothing is stopped", "isn't room" in full and "isn't room" in out and "had stopped" not in out, (full, out))
    for _ in range(3): vm.run("stop busy")
    out = vm.run("files"); check("and work again with some", "Welcome.txt" in out and "had stopped" not in out, out)
    for name in ("samples", "desk"):
        vm.run(f"stop {name}", "y"); out = vm.run("show Welcome.txt"); check(f"after '{name}' was stopped, files come back by themselves", "Welcome to Cairn" in out, out)
    vm.run("stop desk", "y"); out = vm.run("status"); check("whoever stops the desk stops the reader too", "samples" not in out and "desk" not in out, out)
    out = vm.run("apps"); check("nobody is offered all files", "use your files" not in out and "May: show text, read what you type, read the file that you name" in re.sub(r"\x1b?[\x10-\x14]", "", out), out[:900]); vm.close()

INTEL = "aw-bits=48"
def on(nvme, iommu=INTEL):
    "`check` for a part that runs once for each kind of drive, and of IOMMU."
    about = ("AMD: " if iommu == "amd" else "") + ("" if nvme is None else "NVMe: ")
    return lambda name, *more: check(about + name, *more)
def amd(f):
    "A part that needs QEMU's AMD IOMMU."
    def run(): f() if AMD else say(f"note  {f.__name__} was left out: it needs QEMU 10.2 or newer")
    run.__name__ = f.__name__; return part(run)
def typed(vm, *keys):
    "Press keys on a real keyboard, after which a command runs, and return what came of it."
    vm.keys(*keys, "ret"); return vm.until(limit=6)
HELLO, NOTHING = "hello", r"(?!)" # a pattern that never comes
USB = dict(extra=["-device", "qemu-xhci,id=usb,addr=0x10"], machine=",i8042=off") # and no keyboard of the older kind
@part
def keyboards():
    "Keyboards on USB. This PC has no other, so what is typed can come in no other way."
    def works(vm, name, limit=20):
        # It may take a moment until the keyboard is set up, and what was pressed before is lost.
        end = time.time() + limit
        while "Hello!" not in (out := typed(vm, *HELLO)) and time.time() < end: vm.send("\x03"); vm.until()
        check(name, "Hello!" in out, out)
    vm = VM(**USB); check("without a keyboard, it says so, and that one can still come", "You can still plug one in" in vm.banner, vm.banner[-300:])
    def plug(what, name, port): vm.command(f"device_add usb-{what},id={name},port={port}")
    plug("kbd", "first", "1"); works(vm, "a keyboard on USB works when it is plugged in")
    vm.command("sendkey a 1200"); time.sleep(1.5); out = vm.until(NOTHING, limit=.5).replace("<TIMEOUT>", ""); check("a key that is held comes again", 5 < len(out) < 40 and set(out) == {"a"}, out)
    time.sleep(1); out = vm.until(NOTHING, limit=.5); check("and not after it was let go", out == "<TIMEOUT>", out); vm.keys("ctrl-c"); vm.until()
    vm.send("busy\r"); time.sleep(1); vm.keys("ctrl-c"); out = vm.until(); check("Ctrl+C stops an app", "busy was stopped" in out, out)
    vm.send("edit\r"); vm.shows(r"\AThis is"); vm.keys("shift-h", "i", "down", "end", "shift-1", "home", "delete")
    check("the other keys work in the editor", *vm.shows(r"\AHiThis is[\s\S]*^othing you change here is kept\.!$")); vm.keys("ctrl-c"); vm.until()
    vm.command("device_del first"); plug("kbd", "first", "1"); works(vm, "it works when it is plugged in again")
    vm.command("device_del first"); plug("hub", "hub", "2"); plug("hub", "next", "2.3"); plug("kbd", "first", "2.3.2"); works(vm, "and behind two hubs")
    vm.command("device_del hub"); plug("kbd", "second", "3"); works(vm, "and another one, after the hubs are gone")
    vm.crash("keyboard"); works(vm, "a driver that crashed is started again"); out = vm.run("status"); check("and there is one of it", len(re.findall(r"keyboard +\w", out)) == 1 and "Devices can't reach" in out, out)
    before = numbers(vm)
    for _ in range(4): vm.command("device_del second"); plug("kbd", "second", "3"); time.sleep(.6)
    works(vm, "it can come and go"); after = numbers(vm); check("and leaves nothing behind", before == after, (before, after)); vm.close()

    vm = VM(extra=["-device", "nec-usb-xhci,id=a", "-device", "qemu-xhci,id=b", "-device", "usb-tablet,bus=a.0", "-device", "usb-hub,bus=b.0,port=2", "-device", "usb-mouse,bus=b.0,port=2.1", "-device", "usb-kbd,bus=b.0,port=2.4"], machine=",i8042=off")
    check("one that is there from the start is ready with the prompt", "USB" not in vm.banner, vm.banner[-300:]); out = typed(vm, *HELLO); check("also with two controllers and other devices", "Hello!" in out, out)
    out = vm.run("status"); check("each controller has a driver of its own", len(re.findall(r"keyboard +\w", out)) == 2, out); vm.close()
    vm = VM(extra=["-device", "qemu-xhci"]); out = typed(vm, *HELLO); check("beside USB, an older keyboard works as before", "Hello!" in out and "If typing does nothing" in vm.banner, (out, vm.banner[-300:])); vm.close()
    vm = VM(extra=["-device", "qemu-xhci"], iommu=None); out = typed(vm, *HELLO); check("without an IOMMU, USB isn't used, and the rest works", "Hello!" in out and "look for VT-d or AMD-Vi" in vm.banner, (out, vm.banner[-400:]))
    out = vm.run("status"); check("and no driver stays", not re.search(r"keyboard +\w", out), out); vm.close()

@part
def usb_kept(iommu=INTEL):
    """On many PCs the firmware says that the USB controller needs some memory, with which it can play an older
    keyboard. The driver gets the controller all the same, once the firmware has let go of it."""
    check = on(None, iommu); A, MB = 0x2000000, 1 << 20; mark = bytes(range(256)) * 16
    def prepare(vm):
        for at in range(A, A + MB, 4096): vm.ram[at:at + 4096] = mark
        if iommu == INTEL: parts = [unit(QEMUS, rest=True), needs(A, MB, place((0x10, 0)))]
        else: parts = [amd_unit(QEMUS_AMD, listed((3, 0x08, 0), (4, 0xFFFF, 0))), amd_needs(A, MB, 0x80)]
        vm.describe(parts)
    vm = VM(**dict(USB, extra=USB["extra"] + ["-device", "usb-kbd"]), memory=192, iommu=iommu, firmware=prepare)
    out = typed(vm, *HELLO); check("a keyboard works on a controller that the firmware says it needs", "Hello!" in out, (out, vm.banner[-300:]))
    for _ in range(3): vm.run("start busy hoarding")
    time.sleep(1.5); vm.run("stop busy"); check("and the firmware's memory is nobody else's", all(vm.ram[at:at + 4096] == mark for at in range(A, A + MB, 4096)))
    vm.crash("keyboard"); time.sleep(2); out = typed(vm, *HELLO); check("also after its driver has crashed", "Hello!" in out, out); vm.close()
@amd
def amd_usb_kept(): usb_kept("amd")

@part
def disk(nvme=None, iommu=INTEL):
    check = on(nvme, iommu); image, data, total = disk_image(); vm = VM(disk=image.name, nvme=nvme, iommu=iommu)
    out = vm.run("drive", "y"); check("finds the disk drive", "holds 2 MB" in out and "something on it" in out, out)
    check("and says each time that it can read all files", "including all your files" in vm.run("drive", "n") and "wasn't allowed" in vm.run("drive", "n"))
    check("only a driver is said to be able to erase the disk", "erase everything" in vm.run("rogue", "n") and "erase" not in vm.run("drive", "n"))
    out = vm.run("drive 0", "y"); check("reads a block", "This is block ze" in out, out)
    out = vm.run("drive 512", "y"); check("a block past the end is refused", "no such block" in out, out)
    out = vm.run("drive check", "y", limit=60); check("every byte of the drive is right", total in out, out); vm.close()
    vm = VM(disk=image.name, iommu=None, nvme=nvme); out = vm.run("drive", "y")
    check("without an IOMMU, the drive isn't used", "so I won't use it" in out, out)
    out = vm.run("status"); check("and it says that devices aren't held back", "doesn't keep devices away" in out, out); vm.close()
    image.seek(0); check("nothing was written to the drive", image.read() == data)

@part
def nvme_disk(): disk(nvme="")
@amd
def amd_disk(): disk(iommu="amd")
@amd
def amd_nvme_disk(): disk(nvme="", iommu="amd")

def as_written(now, data):
    "Whether a drive that had `data` has changed as `rogue write` says, and the first blocks that are wrong."
    last = len(data) // 4096 - 1; right = bytearray(data)
    for block in [*range(20, 34), 40, last]:
        right[block * 4096:(block + 1) * 4096] = bytes((i * 7 + block * 13 + (i >> 8)) % 256 for i in range(4096))
    return now == right, [i for i in range(last + 1) if now[i * 4096:][:4096] != right[i * 4096:][:4096]][:9]
@part
def writing(nvme=None):
    "Writes to the drive, which no app but a driver can do yet. `rogue write` says which blocks."
    check = on(nvme); image, data, _ = disk_image(); vm = VM(disk=image.name, nvme=nvme)
    out = vm.run("rogue write", "y"); check("what is written comes back", "All of it came back" in out, out); vm.close()
    image.seek(0); check("it is on the drive, and nothing else has changed", *as_written(image.read(), data))
    # QEMU's NVMe drive doesn't tell beforehand. It only refuses.
    image, data, _ = disk_image(); vm = VM(disk=image.name + ",readonly=on", nvme=nvme)
    out = vm.run("rogue write", "y"); check("a drive that can't be written says so", ("the drive can't be written" if nvme is None else "the drive reported an error") in out, out); vm.close()
    image.seek(0); check("and stays as it is", image.read() == data)
    # Everything works but making it safe.
    with tempfile.NamedTemporaryFile("w", suffix=".conf") as rules:
        rules.write('[inject-error]\nevent = "flush_to_disk"\nerrno = "5"\nonce = "off"\n'); rules.flush()
        vm = VM(disk=f"blkdebug:{rules.name}:{image.name}", nvme=nvme); out = vm.run("rogue write", "y"); check("a flush that fails is reported", "It went wrong: the drive reported an error" in out, out); vm.close()

@part
def nvme_writing(): writing(nvme="")

@part
def nvme_forms():
    "NVMe drives differ in more ways than virtio ones."
    def tried(name, **options):
        image, data, total = disk_image(); vm = VM(disk=image.name, **options)
        out = vm.run("drive check", "y", limit=60); check(f"NVMe: {name} can be read", total in out, out)
        out = vm.run("rogue write", "y"); check("NVMe: but not while the disk service has it", "another app" in out, out); vm.run("stop disk", "y")
        out = vm.run("rogue write", "y"); vm.close(); image.seek(0); right, wrong = as_written(image.read(), data)
        check(f"NVMe: and written, and nothing else changes", "All of it came back" in out and right, (out, wrong))
    tried("a drive with pieces of 4096 bytes", nvme="logical_block_size=4096,physical_block_size=4096")
    tried("a drive that takes only 8 KB at once", nvme="mdts=1")
    def parts(*parts):
        "A drive that is divided: an image and options for each part."
        extra = ["-device", "nvme,id=nvme,serial=1"]
        for i, (image, options) in enumerate(parts): extra += ["-drive", f"if=none,id=part{i},format=raw,file={image.name}", "-device", f"nvme-ns,bus=nvme,drive=part{i},{options}"]
        return VM(extra=extra)
    (first, data, total), (second, _, _) = disk_image(), disk_image(); second.seek(0); second.write(b"another"); second.flush()
    vm = parts((second, "nsid=7"), (first, "nsid=3")); out = vm.run("drive check", "y", limit=60); check("NVMe: of a drive in two parts, the first is used", total in out, out); vm.close()
    vm = parts(); out = vm.run("drive", "y"); check("NVMe: a drive without any part is explained", "no space set up" in out, out); vm.close()
    vm = parts((first, "nsid=1,ms=8")); out = vm.run("drive", "y"); check("NVMe: so is one with extra bytes in each piece", "formatted in a way that I can't use" in out, out); vm.close()
    first.seek(0); check("NVMe: reading changes nothing", first.read() == data)

@part
def late(nvme=None, iommu=INTEL):
    "A drive that is asked for something, and answers after its driver has ended."
    check = on(nvme, iommu); image, data, _ = disk_image()
    # After the first 14 blocks, this drive does nothing for almost two minutes.
    vm = VM(disk=image.name + ",throttling.iops-total=1,throttling.iops-size=512", nvme=nvme, iommu=iommu)
    out = vm.run("drive check", "y", limit=40); check("a drive that doesn't answer is given up", "the drive didn't answer" in out, out)
    def places():
        "Where in memory the blocks are that it was asked for last."
        vm.ask(f'pmemsave 0 {vm.memory << 20} "{vm.dir}/memory"'); memory = open(f"{vm.dir}/memory", "rb").read()
        return [memory.find(data[n * 4096:][:64]) for n in range(14, 28)]
    before = places(); vm.ask("block_set_io_throttle disk 0 0 0 0 0 0"); time.sleep(1); after = places()
    check("what it still sends lands in nobody's memory", before == after, (before, after))
    out = vm.run("drive check", "y", limit=60); check("and the next driver can use it", "blocks can be read" in out, out); vm.close()
@part
def nvme_late(): late(nvme="")
@amd
def amd_nvme_late(): late(nvme="", iommu="amd")

@part
def nvme_rogue(): rogue(nvme="")
@amd
def amd_rogue(): rogue(iommu="amd")
@amd
def amd_nvme_rogue(): rogue(nvme="", iommu="amd")

@part
def rogue(nvme=None, iommu=INTEL):
    check = on(nvme, iommu); image, data, total = disk_image(); vm = VM(disk=image.name, nvme=nvme, iommu=iommu); vm.run("drive", "y")
    out = vm.run("rogue", "y"); check("a drive has one driver at a time", "another app is controlling the drive" in out, out)
    vm.run("stop disk", "y"); vm.run("rogue", "y"); before = numbers(vm)
    for attack in ("kernel", "nearby"):
        out = vm.run(f"rogue {attack}", "y"); check(f"a rogue driver can't reach '{attack}' memory", "reach memory that isn't its own" in out and "Still" not in out, out)
    out = vm.run("rogue registers", "y", limit=60); check("a driver can't use up the kernel's memory", "I was refused" in out, out)
    after = numbers(vm); check("a rogue driver's memory comes back", before and after and before[0] == after[0], (before, after))
    out = vm.run("drive check", "y", limit=60); check("the drive works again after it", total in out, out)
    vm.send("rogue interrupt\ry"); vm.until(limit=8); vm.send("stop disk\ry"); vm.until(limit=5)
    vm.send("rogue interrupt\ry"); vm.until(limit=8); vm.send("hello\r")
    say(("ok    " if "Hello!" in vm.until(limit=8) else "note  QEMU's own gap (see docs/STATUS.md): ") + ("AMD: " if iommu == "amd" else "") + "a rogue driver can't fake an interrupt"); vm.close()
    if iommu == INTEL:
        vm = VM(disk=image.name, iommu="aw-bits=39", nvme=nvme); out = vm.run("drive", "y"); check("works with a 39-bit IOMMU", "holds 2 MB" in out, out)
        vm.run("stop disk", "y"); out = vm.run("rogue", "y"); check("and confines the drive with it", "reach memory" in out, out); vm.close()
    image.seek(0); check("a rogue driver wrote nothing to the drive", image.read() == data)

class Unit:
    """Stands in for a second IOMMU, since QEMU has only one. It is a piece of shared memory where the
    registers would be, and answers commands as Intel's specification says, but it stops no device.
    The firmware left everything on, and some of the registers lie beyond the first page."""
    FAULTS, CACHE = 0x1000, 0x1100
    def __init__(self):
        self.file = tempfile.NamedTemporaryFile(); self.file.truncate(1 << 20)
        self.memory = mmap.mmap(self.file.fileno(), 0); self.small, self.big = memoryview(self.memory).cast("I"), memoryview(self.memory).cast("Q")
        self.extra = ["-object", f"memory-backend-file,id=unit,share=on,size=1M,mem-path={self.file.name}", "-device", "ivshmem-plain,memdev=unit,addr=0x1c"]
        self.root, self.orders, self.forgot, self.flushed = 0, [], 0, 0
    def place(self, vm):
        "Where the computer has it."
        return int(re.search(r"Bus +0, device +28,.*?BAR2:[^\n]* at 0x([0-9a-f]+)", vm.ask("info pci"), re.S)[1], 16)
    def start(self):
        # Four levels of tables, 256 numbers, old enough to need a push, and memory closed by the firmware.
        self.big[1] = 2 | 1 << 4 | 1 << 5 | 1 << 10 | (self.FAULTS >> 4) << 24; self.big[2] = 1 << 3 | (self.CACHE >> 4) << 8
        self.small[0x1C // 4] = 1 << 31 | 1 << 26 | 1 << 25 | 1 << 23; self.small[0x64 // 4] = 1 << 31 | 1
        self.small[0x18 // 4] = 1 # No order has this bit, so it means that there is none.
        threading.Thread(target=self._work, daemon=True).start()
    def _work(self):
        while True:
            order = self.small[0x18 // 4]
            if not order & 1:
                self.small[0x18 // 4] = 1; self.orders.append(order); self.flushed += order >> 27 & 1
                if order >> 30 & 1: self.root = self.big[0x20 // 8]
                self.small[0x1C // 4] = order & (1 << 31 | 1 << 26 | 1 << 25 | 1 << 23) | (self.small[0x1C // 4] | order) & (1 << 30 | 1 << 24)
            for at in (0x28, self.CACHE + 8):
                if self.big[at // 8] >> 63: self.big[at // 8] = 0; self.forgot += 1
            time.sleep(.0005)
    def reach(self, ram):
        "What its tables let devices reach: {(bus, device and function): [pages]}."
        def table(at): return struct.unpack_from("<512Q", ram, at & ~0xFFF)
        def pages(at, level, start=0):
            for i, entry in enumerate(table(at)):
                here = start + (i << 12 + 9 * level)
                if entry & 3 and level: yield from pages(entry, level - 1, here)
                elif entry & 3: yield here, entry & ~0xFFF, entry & 3
        return {(bus, i // 2): list(pages(entry, 3)) for bus, top in enumerate(table(self.root)[::2]) if top & 1
                for i, entry in enumerate(table(top)) if i % 2 == 0 and entry & 1}

def place(*path, kind=1, bus=0): return struct.pack("<BBHBB", kind, 6 + 2 * len(path), 0, 0, bus) + bytes(n for step in path for n in step)
def unit(base, *places, rest=False): return struct.pack("<HHBBHQ", 0, 16 + len(b"".join(places)), rest, 0, 0, base) + b"".join(places)
def needs(start, size, *places): return struct.pack("<HHHHQQ", 1, 24 + len(b"".join(places)), 0, 0, start, start + size - 1) + b"".join(places)
QEMUS = 0xFED90000 # where QEMU's own IOMMU is

class Copier:
    "A device of QEMU's that copies memory when it is told to: `edu`. It holds what it read last."
    def __init__(self, vm, number, bus=0):
        self.vm, self.config = vm, struct.unpack_from("<Q", vm.ram, vm.tables[b"MCFG"] + 44)[0] + (bus << 20 | number << 15)
        self.base = int(re.search(rf"Bus +{bus}, device +{number},.*?BAR0:[^\n]* at 0x([0-9a-f]+)", vm.ask("info pci"), re.S)[1], 16)
    def _go(self, start, to, size, order):
        words = [(self.base + at, struct.pack("<Q", n)) for at, n in ((0x80, start), (0x88, to), (0x90, size), (0x98, order))]
        self.vm.poke((self.config + 4, b"\x06\x00"), *words); time.sleep(.6)
    def take(self, at, size=64): self._go(at, 0x40000, size, 1)
    def put(self, at, size=64): self._go(0x40000, at, size, 3)

@part
def units():
    """What a real PC's firmware says, which QEMU's doesn't: several IOMMUs, and memory that devices still
    need after the start. The firmware's table is changed before Cairn sees it."""
    image, data, total = disk_image(); second = Unit()
    def copier(name, place): return ["-device", f"edu,id={name},{place}"]
    extra = [*second.extra, *copier("owner", "addr=0x10"), *copier("other", "addr=0x11"), "-device", "pcie-root-port,id=way,addr=0x12,chassis=1",
             *copier("behind", "bus=way,addr=0"), *copier("greedy", "addr=0x13")]
    # Two pieces that touch, and one by itself. Cairn would use all of this soon if it could.
    A, B, C, MB = 0x2000000, 0x2100000, 0x2300000, 1 << 20; mark = bytes(range(256)) * 16; copiers = {}
    def prepare(vm):
        for at in range(A, C + MB, 4096): vm.ram[at:at + 4096] = mark
        for name, where in dict(owner=(0x10,), other=(0x11,), behind=(0, 1), greedy=(0x13,)).items():
            c = copiers[name] = Copier(vm, *where); vm.ram[A:A + 64] = name.encode().ljust(64); c.take(A); c.put(A + 4096)
            check(f"before Cairn starts, the device '{name}' reaches memory", vm.ram[A + 4096:][:64] == name.encode().ljust(64), (vm.ram[A + 4096:][:8], hex(c.base), re.findall(r"BAR0:[^\n]*", vm.ask("info pci"))))
        vm.ram[A:A + 8192] = mark * 2; second.start()
        vm.describe([unit(second.place(vm), place((0x1D, 0)), place((0x1E, 0), kind=2)), unit(QEMUS, rest=True),
                     needs(A, MB, place((0x10, 0))), needs(B, 4096, place((0x10, 0)), place((0x1D, 0))), needs(C, MB, place((0x12, 0), (0, 0))),
                     needs(0, vm.memory << 20, place((0x13, 0)))]) # as if the firmware were mad
    vm = VM(memory=192, disk=image.name, extra=extra, firmware=prepare)
    out = vm.run("status"); check("with two IOMMUs, devices are held back", "Devices can't reach memory" in out, (out, second.orders))
    check("the second is on, for interrupts too", second.small[0x1C // 4] & (1 << 31 | 1 << 25) == 1 << 31 | 1 << 25, hex(second.small[0x1C // 4]))
    check("and no longer as the firmware left it", not second.small[0x1C // 4] & (1 << 26 | 1 << 23) and second.small[0x64 // 4] == 0, (hex(second.small[0x1C // 4]), hex(second.small[0x64 // 4])))
    check("it was told to forget and to push", second.forgot >= 2 and second.flushed, (second.forgot, second.flushed))
    reach = second.reach(vm.ram); check("it lets only the device on its list reach what that needs", reach == {(0, 0x1D << 3): [(B, B, 3)]}, reach)
    out = vm.run("drive check", "y", limit=60); check("a drive works under the other", total in out, out)
    # Use some memory, and give it back.
    for _ in range(3): vm.run("start busy hoarding")
    time.sleep(2); vm.run("stop busy")
    same = [at for at in range(A, C + MB, 4096) if not B + 4096 <= at < C and vm.ram[at:at + 4096] != mark]
    check("nobody else gets memory that devices still need", not same, [hex(a) for a in same[:5]])
    def tried(name, at):
        "Whether a device can write there."
        before = vm.ram[at:at + 64]; copiers[name].put(at); now = vm.ram[at:at + 64]; vm.ram[at:at + 64] = before; return now != before
    for name, at, can in (("owner", A + 8192, True), ("owner", B, True), ("owner", C, False), ("behind", C + 4096, True), ("behind", A, False), ("other", A, False), ("greedy", A, False)):
        got = tried(name, at); check(f"the device '{name}' {'still reaches' if can else 'can no longer reach'} {at:#x}", got == can, got)
    check("and Cairn goes on", "Hello!" in vm.run("hello")); vm.close()

    # A unit that doesn't answer, and a drive that the firmware still needs.
    def drive(vm): return int(re.search(r"Bus +0, device +(\d+), function 0:\s+SCSI controller", vm.ask("info pci"))[1])
    for name, listed, needed in (("a drive that the firmware still needs isn't used", (0x1D, 0), True), ("nor one under an IOMMU that doesn't answer", None, False)):
        dead = Unit()
        def prepare(vm):
            d = (drive(vm), 0); vm.describe([unit(dead.place(vm), place(listed or d)), unit(QEMUS, rest=True), *([needs(A, MB, place(d))] if needed else [])])
        vm = VM(memory=192, disk=image.name, extra=dead.extra, firmware=prepare); out = vm.run("drive", "y"); check(name, "so I won't use it" in out, out)
        out = vm.run("status"); check("with one IOMMU that doesn't answer, it says that only some devices are held back", "Only some devices" in out, out); vm.close()
    image.seek(0); check("and nothing was written to the drive", image.read() == data)

class AmdUnit:
    """The same for AMD's: a piece of shared memory that answers orders as AMD's specification says, but stops
    no device. It is an old one, which can't forget everything at once, and the firmware left everything on."""
    CONTROL, STATE, ORDERS, LEFT_OUT = 0x18 // 8, 0x2020 // 8, 0x2000 // 8, 0x20 // 8
    def __init__(self):
        self.file = tempfile.NamedTemporaryFile(); self.file.truncate(1 << 20)
        self.big = memoryview(mmap.mmap(self.file.fileno(), 0)).cast("Q"); self.told = {}
        self.extra = ["-object", f"memory-backend-file,id=unit,share=on,size=1M,mem-path={self.file.name}", "-device", "ivshmem-plain,memdev=unit,addr=0x1c"]
    place = Unit.place
    def start(self, vm):
        self.ram = vm.ram; self.big[self.CONTROL] = (1 << 64) - 1 & ~(1 << 20); self.big[self.LEFT_OUT] = 0x2000003; self.big[self.LEFT_OUT + 1] = 0x2FFF000
        self.big[self.ORDERS] = self.big[self.ORDERS + 1] = 0x40; self.big[self.STATE] = 1 << 3 | 1 << 4
        threading.Thread(target=self._work, daemon=True).start()
    def _work(self):
        while True:
            control, state = self.big[self.CONTROL], self.big[self.STATE]
            if state & 0x667 == 0x667: state &= ~0x667 # Writing ones clears them.
            self.big[self.STATE] = state & ~0x18 | (control >> 2 & control & 1) << 3 | (control >> 12 & control & 1) << 4
            at, end = self.big[self.ORDERS], self.big[self.ORDERS + 1]
            if control & 1 and control >> 12 & 1 and at != end:
                start = self.big[1] & 0xF_FFFF_FFFF_F000
                while at != end:
                    a, b = struct.unpack_from("<2Q", self.ram, start + at); at = (at + 16) % 4096
                    if a >> 60 == 1: struct.pack_into("<Q", self.ram, a & 0xF_FFFF_FFFF_FFF8, b)
                    else: self.told.setdefault(a >> 60, set()).add(a >> 32 & 0xFFFF if a >> 60 == 3 else a & 0xFFFF)
                self.big[self.ORDERS] = at
            else: time.sleep(.0005)
    def reach(self):
        "What its table lets devices reach: {device: [(address, page, rights)]}, and the devices that aren't refused all else."
        def pages(at, level, start=0):
            for i, entry in enumerate(struct.unpack_from("<512Q", self.ram, at & 0xF_FFFF_FFFF_F000)):
                here = start + (i << 3 + 9 * level)
                if entry & 1 and entry >> 9 & 7: assert entry >> 9 & 7 == level - 1; yield from pages(entry, level - 1, here)
                elif entry & 1: yield here, entry & 0xF_FFFF_FFFF_F000, entry >> 61 & 3
        table, size = self.big[0] & 0xF_FFFF_FFFF_F000, (self.big[0] & 0xFFF) + 1; can, loose, seen = {}, [], {}
        for device, (a, b, c, d) in enumerate(struct.iter_unpack("<4Q", self.ram[table:table + size * 4096])):
            if a & 3 != 3 or a >> 9 & 7 != 4 or c & ~(1 << 5) != 1 or d: loose.append(device) # interrupts: a list, and it's empty
            if a not in seen: seen[a] = list(pages(a, 4))
            if a >> 61 & 3: can[device] = seen[a]
            elif seen[a]: loose.append(device)
        return can, loose, device + 1

def listed(*entries): return b"".join(struct.pack("<BHB", kind, device, 0) + (struct.pack("<I", seen_as << 8) if kind & 0x40 else b"") for kind, device, seen_as in entries)
def amd_unit(base, devices, kind=0x10): return struct.pack("<BBHHHQHHI", kind, 1, (24 if kind == 0x10 else 40) + len(devices), 2, 0x40, base, 0, 0, 0) + bytes(0 if kind == 0x10 else 16) + devices
def amd_needs(start, size, first, last=None, flags=7): return struct.pack("<BBHHHQQQ", 0x21 if last is None else 0x22, flags, 32, first, last or 0, 0, start, size)
QEMUS_AMD = 0xFED80000

@amd
def amd_units():
    "As `units`, for AMD's. The firmware's table is another, with its own ways to name devices."
    image, data, total = disk_image(); second = AmdUnit()
    def copier(name, place): return ["-device", f"edu,id={name},{place}"]
    extra = [*second.extra, *copier("owner", "addr=0x10"), *copier("other", "addr=0x11"), "-device", "pcie-root-port,id=way,addr=0x12,chassis=1", *copier("behind", "bus=way,addr=0"),
             *copier("greedy", "addr=0x13"), "-device", "pcie-pci-bridge,id=old,addr=0x14", *copier("bridged", "bus=old,addr=1")]
    A, B, C, D, MB = 0x2000000, 0x2100000, 0x2300000, 0x2400000, 1 << 20; mark = bytes(range(256)) * 16; copiers = {}
    # All but the bridge to the processor, as on real PCs, and what the other unit has. The one behind the old bridge is seen as the bridge.
    rest = listed((3, 0x08, 0), (4, 0xE7, 0), (3, 0xF8, 0), (4, 0xFFFF, 0), (0x42, 0x208, 0x200))
    def prepare(vm):
        for at in range(A, D + 4096, 4096): vm.ram[at:at + 4096] = mark
        for name, where in dict(owner=(0x10,), other=(0x11,), behind=(0, 1), greedy=(0x13,), bridged=(1, 2)).items():
            c = copiers[name] = Copier(vm, *where); vm.ram[A:A + 64] = name.encode().ljust(64); c.take(A); c.put(A + 4096)
            check(f"AMD: before Cairn starts, the device '{name}' reaches memory", vm.ram[A + 4096:][:64] == name.encode().ljust(64), (vm.ram[A + 4096:][:8], hex(c.base), re.findall(r"BAR0:[^\n]*", vm.ask("info pci"))))
        vm.ram[A:A + 8192] = mark * 2; second.start(vm)
        vm.describe([amd_unit(second.place(vm), listed((2, 0xE8, 0), (3, 0xF0, 0), (4, 0xF7, 0))), amd_unit(QEMUS_AMD, rest), amd_unit(QEMUS_AMD, rest, 0x11),
                     amd_needs(A, MB, 0x80), amd_needs(B, 4096, 0x80, flags=8), amd_needs(B, 4096, 0xE8), amd_needs(C, MB, 0x100, 0x107, flags=3), amd_needs(D, 4096, 0x208),
                     amd_needs(A, MB, 0x88, flags=0), amd_needs(0, vm.memory << 20, 0x98)]) # the last as if the firmware were mad
    vm = VM(memory=192, disk=image.name, iommu="amd", extra=extra, firmware=prepare)
    out = vm.run("status"); control = second.big[second.CONTROL]; check("AMD: with two IOMMUs, devices are held back", "Devices can't reach memory" in out, (out, hex(control)))
    check("AMD: the second is on, as we want it and not as the firmware left it", control & (0x1F | 0xF << 8 | 0x3F << 12 | 1 << 25 | 0x1FF << 28 | 3 << 50) == 0x1407, hex(control))
    check("AMD: no memory is open to all devices any more", second.big[second.LEFT_OUT] == 0, hex(second.big[second.LEFT_OUT]))
    check("AMD: it was told to forget everything", all(len(second.told.get(n, ())) == 65536 for n in (2, 3, 5)), {n: len(t) for n, t in second.told.items()})
    can, loose, count = second.reach(); check("AMD: every device that there could be is refused all but that", count == 65536 and not loose, (count, loose[:5]))
    def whole(start, size, rights): return [(at, at, rights) for at in range(start, start + size, 4096)]
    wanted = {0x80: whole(A, MB, 3) + whole(B, 4096, 3), 0xE8: whole(B, 4096, 3), 0x200: whole(D, 4096, 3), 0x208: whole(D, 4096, 3), **{n: whole(C, MB, 1) for n in range(0x100, 0x108)}}
    check("AMD: only devices that need some memory reach that, and some only read it", can == wanted, {hex(n): (len(p), p[:1]) for n, p in can.items()})
    out = vm.run("drive check", "y", limit=60); check("AMD: a drive works under the other", total in out, out)
    second.big[second.STATE] |= 1; time.sleep(.5); check("AMD: when its list of events was full, it is emptied", second.big[second.STATE] & 9 == 8, hex(second.big[second.STATE]))
    for _ in range(3): vm.run("start busy hoarding")
    time.sleep(2); vm.run("stop busy")
    same = [at for at in range(A, D + 4096, 4096) if not B + 4096 <= at < C and vm.ram[at:at + 4096] != mark]
    check("AMD: nobody else gets memory that devices still need", not same, [hex(a) for a in same[:5]])
    def tried(name, at):
        "Whether a device can write there."
        before = vm.ram[at:at + 64]; copiers[name].put(at); now = vm.ram[at:at + 64]; vm.ram[at:at + 64] = before; return now != before
    for name, at, can in (("owner", A + 8192, True), ("owner", B, True), ("owner", C, False), ("behind", C + 4096, False), ("behind", A, False), ("bridged", D, True), ("bridged", A, False), ("other", A, False), ("greedy", A, False)):
        got = tried(name, at); check(f"AMD: the device '{name}' {'can still' if can else 'can not'} write to {at:#x}", got == can, got)
    check("AMD: and Cairn goes on", "Hello!" in vm.run("hello")); vm.close()

    def drive(vm): return int(re.search(r"Bus +0, device +(\d+), function 0:\s+SCSI controller", vm.ask("info pci"))[1]) << 3
    for name, needed in (("a drive isn't used if the firmware says that all devices still need some memory", True), ("nor one under an IOMMU that doesn't answer", False)):
        dead = AmdUnit()
        def prepare(vm):
            d = drive(vm); every = bytearray(amd_needs(A, MB, 0)); every[0] = 0x20
            vm.describe([amd_unit(dead.place(vm), listed((2, 0xE8 if needed else d, 0))), amd_unit(QEMUS_AMD, listed((1, 0, 0))), *([bytes(every)] if needed else [])])
        vm = VM(memory=192, disk=image.name, iommu="amd", extra=dead.extra, firmware=prepare); out = vm.run("drive", "y"); check(f"AMD: {name}", "so I won't use it" in out, out)
        out = vm.run("status"); check("AMD: with one IOMMU that doesn't answer, it says that only some devices are held back", "Only some devices" in out, out); vm.close()
    image.seek(0); check("AMD: and nothing was written to the drive", image.read() == data)

def through(vm):
    "The devices that QEMU's own IOMMU, of Intel's kind, lets through to all memory."
    def number(at): return int(re.search(r": 0x([0-9a-f]{16})", vm.ask(f"xp /1gx {at:#x}"))[1], 16)
    def table(at): return struct.unpack_from("<512Q", vm.ram, at & ~0xFFF)
    return [bus << 8 | i // 2 for bus, top in enumerate(table(number(QEMUS + 0x20))[::2]) if top & 1 for i, entry in enumerate(table(top)) if i % 2 == 0 and entry & 15 == 9]
VGA = 1 << 3 # the place of QEMU's graphics chip
@part
def choices():
    """What can be chosen at the start, for when the last one went wrong. On a PC whose only keyboard is on USB, a dark
    picture mustn't cost the keyboard too."""
    usb = dict(USB, extra=USB["extra"] + ["-device", "usb-kbd"])
    def nothing(vm): check("the question waits for an answer", "<TIMEOUT>" in vm.until(r"Cairn is ready", limit=1.5))
    vm = VM(**usb, choose=nothing); out = typed(vm, *HELLO); check("it starts by itself if nobody answers", "Hello!" in out, out); out = vm.run("status"); check("with all devices held back", "Devices can't reach" in out, out); vm.close()
    def press(vm): vm.keys("x", "p"); check("the firmware's keyboard on USB can answer", "may use all memory this time" in vm.until(r"this time\."))
    vm = VM(**usb, memory=192, firmware=lambda vm: None, choose=press); out = typed(vm, *HELLO); check("after P, a keyboard on USB still works", "Hello!" in out, (out, vm.banner[-300:]))
    got = through(vm); check("the graphics chip reaches all memory, and nothing else does", got == [VGA], got); out = vm.run("status"); check("and it says that not all are held back", "Only some devices" in out, out); vm.close()
    vm = VM(**usb, memory=192, firmware=lambda vm: None); got = through(vm); check("without P, no device does", got == [], got); vm.close()
    # As on real PCs: graphics have an IOMMU of their own, which the firmware left on.
    second = Unit(); before = []
    def prepare(vm): second.start(); before[:] = second.small[:0x400]; vm.describe([unit(second.place(vm), place((VGA >> 3, 0))), unit(QEMUS, rest=True)])
    vm = VM(memory=192, extra=[*second.extra, *usb["extra"]], machine=usb["machine"], firmware=prepare, choose="P"); out = typed(vm, *HELLO); check("also if graphics have an IOMMU of their own", "Hello!" in out, out)
    check("which then stays as it was", not second.orders and list(second.small[:0x400]) == before, second.orders); got = through(vm); check("and the other lets nothing through", got == [], got); vm.close()
    vm = VM(extra=["-device", "qemu-xhci", "-device", "usb-kbd"], choose="k"); check("after K, it says that USB is the firmware's", "You chose to leave USB" in vm.banner, vm.banner[-300:])
    out = vm.run("status"); check("there is no driver, and devices are held back", not re.search(r"keyboard +\w", out) and "Devices can't reach" in out, out); vm.close()
    vm = VM(extra=["-device", "qemu-xhci"], choose="v"); state = re.search(r": 0x([0-9a-f]{8})", vm.ask("xp /1wx 0xfed9001c")); check("after V, the IOMMU is left alone", state and int(state[1], 16) >> 31 == 0, state and state[0])
    out = vm.run("status"); check("and it says so", "You chose to start without" in vm.banner and "doesn't keep devices away" in out and not re.search(r"keyboard +\w", out), (vm.banner[-300:], out)); vm.close()
@amd
def amd_choices():
    second = AmdUnit(); usb = ["-device", "qemu-xhci", "-device", "usb-kbd"]
    def prepare(vm): second.start(vm); vm.describe([amd_unit(second.place(vm), listed((2, 0xE8, 0))), amd_unit(QEMUS_AMD, listed((3, 0x08, 0), (4, 0xE7, 0), (3, 0xF8, 0), (4, 0xFFFF, 0)))])
    vm = VM(memory=192, iommu="amd", extra=[*second.extra, *usb], machine=",i8042=off", firmware=prepare, choose="p"); out = typed(vm, *HELLO); check("AMD: after P, a keyboard on USB still works", "Hello!" in out, out)
    first = struct.unpack_from("<Q", vm.ram, (second.big[0] & 0xF_FFFF_FFFF_F000) + VGA * 32)[0]; can, loose, _ = second.reach()
    check("AMD: the graphics chip reaches all memory, and nothing else does", first == 3 | 3 << 61 and loose == [VGA], (hex(first), loose[:5])); out = vm.run("status"); check("AMD: and it says so", "Only some devices" in out, out); vm.close()

@part
def machines():
    for memory, cpu in ((96, "qemu64"), (4096, "max")):
        vm = VM(memory=memory, cpu=cpu)
        check(f"runs with {memory} MB on '{cpu}'", "Hello!" in vm.run("hello") and "isn't its own" in vm.run("breakout read", "y")); vm.close()
    vm = VM(machine=",i8042=off"); check("says so if there is no keyboard", "only type through the serial port" in vm.banner and "found no USB controller" in vm.banner and "Hello!" in vm.run("hello"), vm.banner[-200:]); vm.close()
    vm = VM(extra=["-device", "qemu-xhci"]); check("says what to do if keys do nothing", "If typing does nothing" in vm.banner and "on USB" in vm.banner, vm.banner[-200:]); vm.close()
    vm = VM(extra=["-device", "qemu-xhci", "-device", "usb-kbd"]); check("and not if there is a keyboard on USB", "typing" not in vm.banner and "USB" not in vm.banner.split("Cairn is ready")[-1], vm.banner[-200:]); vm.close()
    def share(vm):
        "Whether an app runs, and how long two of Cairn's seconds really take. The app can't tell if Cairn's clock is wrong."
        start = time.time(); out = vm.run("breakout share", "y", limit=30); return "I got" in out, time.time() - start
    # With a processor number this high, the firmware switches to the newer interrupt mode itself.
    for name, options in (("where the firmware chose x2APIC", dict(memory=768, iommu="aw-bits=48,eim=on", extra=["-smp", "1,maxcpus=288,sockets=288",
                              "-device", "max-x86_64-cpu,socket-id=287,core-id=0,thread-id=0"])), ("without x2APIC", dict(cpu="max,-x2apic"))):
        vm = VM(**options); ok, took = share(vm); check(f"runs {name}, and time is right", ok and 1.9 < took < 6, took); vm.close()
    # QEMU shows which mode is on only when it imitates the processor.
    vm = VM(accel="tcg"); state = vm.ask("info lapic"); check("switches to x2APIC by itself", re.search(r"LDR\s+0x0*1\b", state), state[:300]); vm.close()
    vm = VM(extra=["-device", "bochs-display,id=second"]); vm.run("hello"); seen = [vm.colours(s)[(0xE9, 0xE4, 0xDA)] for s in ("", "second")]
    check("shows the same on two screens", min(seen) > 300, seen); vm.close()

@part
def stick():
    """The way to start it on a real PC: from a USB stick, beside drives that belong to somebody. The NVMe
    drive says that it is one of Intel's. Cairn has a driver that could use it, and mustn't get it."""
    drives = [disk_image() for _ in range(2)]; extra = []
    for i, (image, _, _) in enumerate(drives):
        extra += ["-drive", f"if=none,id=own{i},format=raw,file={image.name}", "-device", ("nvme,serial=1,drive=own0,use-intel-id=on", "ide-hd,drive=own1")[i]]
    vm = VM(extra=extra, stick=True, memory=3072)
    check("starts from a USB stick", "Hello!" in vm.run("hello"), vm.banner[-300:])
    vm.command("device_add usb-kbd,id=typing"); time.sleep(1.5); out = typed(vm, *HELLO); check("with a keyboard beside it", "Hello!" in out, out)
    out = vm.run("drive", "y"); check("a PC's own drives aren't found", "no disk drive" in out, out)
    seen = vm.ask("info pci"); check("though one of them is an NVMe drive of a real make", "8086:5845" in seen, seen)
    out = vm.run("rogue write", "y"); check("nor can a driver that would write to them get one", "wasn't given a drive" in out, out)
    # Its status register, where bit 31 says that it's on, as QEMU's own IOMMU has it.
    out = vm.ask("xp /1wx 0xfed9001c"); state = re.search(r": 0x([0-9a-f]{8})", out)
    check("without a drive for Cairn, the IOMMU is on too", state and int(state[1], 16) >> 31 == 1, out)
    out = vm.run("status"); check("and it says that devices are held back", "Devices can't reach memory" in out, out)
    vm.send("off\r"); out = vm.until(limit=10); check("and it switches off", out.endswith("<ENDED>"), out)
    vm.close(); check("and nothing is written to them", all(open(i.name, "rb").read() == d for i, d, _ in drives))
    image, data, _ = disk_image(); vm = VM(disk=image.name, nvme="", extra=extra); out = vm.run("rogue write", "y"); vm.close(); image.seek(0)
    check("beside a drive for Cairn, only that one is written", "All of it came back" in out and as_written(image.read(), data)[0] and all(open(i.name, "rb").read() == d for i, d, _ in drives), out)
    if AMD:
        vm = VM(extra=extra, stick=True, memory=3072, iommu="amd"); out = vm.run("status"); check("AMD: without a drive for Cairn, devices are held back too", "Devices can't reach memory" in out, out)
        out = vm.run("drive", "y"); check("AMD: a PC's own drives aren't found", "no disk drive" in out, out); vm.close()
    vm = VM(disk=drives[0][0].name); state = re.search(r": 0x([0-9a-f]{8})", vm.ask("xp /1wx 0xfed9001c"))
    check("with a drive for Cairn, the IOMMU is on", state and int(state[1], 16) >> 31 == 1, state and state[0]); vm.close()

@part
def stopping():
    "When the kernel can't go on, the screen says why, in place of what it showed."
    text, prompt = (0xE9, 0xE4, 0xDA), (0xF2, 0xC4, 0x6D)
    def said_so(vm):
        "The dots of text, once it is all there. The serial port gets the message before the screen does."
        last = None
        for _ in range(8):
            c = vm.colours(); now = (c[text], c[prompt])
            if now == last and now[0] > 1500 and now[1] == 0: return now[0]
            last = now
        return 0
    vm = VM(memory=52, ready=r"needed\r\n$|\n> $"); small = said_so(vm); check("with too little memory, the screen says so", small, vm.banner[-200:]); vm.close()
    for doing in ("an app runs", "nothing runs"):
        vm = VM(extra=["-no-reboot"]); vm.run("hello"); shown = vm.colours()
        if doing == "an app runs": vm.run("start busy")
        vm.command("mce 0 1 0xbd00000000000000 0x4 0 0"); out = vm.until(r"number 18\)\r\n$", limit=5); dots = said_so(vm)
        check(f"a hardware error while {doing} is explained on the screen", shown[prompt] > 0 and "hardware reported" in out and dots, (out, dots))
        # The rest of the message is the same for both, so the reasons have to make a difference.
        check("with the reason", dots and dots != small, (dots, small))
        vm.send("hello\r"); after = vm.until(limit=2); state = vm.ask("info registers"); flags = int(re.search(r"RFL=([0-9a-f]+)", state)[1], 16)
        check("and nothing goes on after it", after == "<TIMEOUT>" and "HLT=1" in state and not flags >> 9 & 1 and said_so(vm) == dots, (after, state[-300:])); vm.close()

def run(f):
    global failed; failed = 0
    try: f()
    except Exception: check(f"the part '{f.__name__}' ran to its end", False, traceback.format_exc())
    atexit._run_exitfuncs() # end its machines, which a process like this one doesn't do by itself
    sys.stdout.flush(); os._exit(min(failed, 100))
wanted = sys.argv[1:] or list(PARTS)
if unknown := [w for w in wanted if w not in PARTS]: sys.exit(f"no part {unknown[0]}; there are: {', '.join(PARTS)}")
# The crates come first: beside compilers, the machines are so slow that they miss their time limits.
# The keyboards come after the other machines: keys are held for a set time, and only so many machines fit beside each other.
# `turns` and `crowds` measure shares of the processor, which mean nothing beside other machines, so each runs by itself.
def stage(w): return 0 if os.path.exists(f"{ROOT}/{w}/Cargo.toml") else 4 if w == "crowds" else 3 if w == "turns" else 2 if w in ("keyboards", "usb_kept", "amd_usb_kept") else 1
for now in range(5):
    together = [w for w in wanted if stage(w) == now]
    processes = [START.Process(target=run, args=(PARTS[w],)) for w in together]
    for p in processes: p.start()
    for p in processes: p.join(); failed += p.exitcode if p.exitcode >= 0 else 1
print(f"{failed} failed" if failed else "all passed")
sys.exit(failed > 0)
