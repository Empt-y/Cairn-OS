"""Runs the system in QEMU and types at it. Set FIRMWARE if OVMF lives elsewhere, and
ACCEL=tcg to have QEMU imitate the processor instead of using the real one."""
import atexit, contextlib, mmap, os, queue, re, shutil, socket, struct, subprocess, tempfile, threading, time
HERE = os.path.dirname(os.path.abspath(__file__))
FIRMWARE = os.environ.get("FIRMWARE") or next((f for f in ("/usr/share/ovmf/OVMF.fd", "/usr/share/edk2/x64/OVMF.4m.fd") if os.path.exists(f)), "OVMF.fd")
# QEMU before 10.2 says that it has AMD's IOMMU, but that one never tells whom it caught.
AMD = "dma-remap" in subprocess.run(["qemu-system-x86_64", "-device", "amd-iommu,help"], capture_output=True, text=True).stdout
ACCEL = os.environ.get("ACCEL") or ("kvm" if os.access("/dev/kvm", os.R_OK | os.W_OK) else "tcg")

class VM:
    def __init__(self, memory=128, cpu="max", extra=(), disk=None, iommu="aw-bits=48", syscall=False, machine="", accel=ACCEL, ready=r"\r\n> $", stick=False, nvme=None, firmware=None, choose=""):
        """`disk` is an image file for a virtio drive, or for an NVMe one if `nvme` holds options for that,
        which can be empty. `iommu` holds the options of Intel's, is "amd" for AMD's, or None to leave it out.
        `syscall` starts the computer with that instruction switched on, as some firmware may leave it.
        `stick` starts it from a USB stick instead of a disk.
        `firmware` is called while the firmware waits, before it starts Cairn. It can change `self.ram`
        and the table about IOMMUs in it, with `describe`.
        `choose` has the keys to press when Cairn asks whether something went wrong the last time, or is a function that
        does something else then.
        `machine` adds to QEMU's own list of options, and `ready` is what to wait for."""
        if iommu is not None: extra = [*extra, "-device", "amd-iommu,intremap=on,dma-remap=on" if iommu == "amd" else f"intel-iommu,intremap=on,{iommu}"]
        self.iommus = b"IVRS" if iommu == "amd" else b"DMAR" # the firmware's table about them
        if disk: extra = [*extra, "-drive", f"if=none,id=disk,format=raw,file={disk}", "-device",
                            "virtio-blk-pci,drive=disk,disable-legacy=on,iommu_platform=on" if nvme is None else f"nvme,drive=disk,serial=1{nvme and ','}{nvme}"]
        self.dir, self.memory = tempfile.mkdtemp(), memory
        if firmware:
            # The computer's memory is a file, so that we can look into it and change it. The firmware waits
            # as for somebody who wants its menu. The empty table makes room for a longer one of ours.
            open(f"{self.dir}/ram", "wb").truncate(memory << 20); open(f"{self.dir}/room", "wb").write(bytes(1024))
            with open(f"{self.dir}/ram", "r+b") as f: self.ram = mmap.mmap(f.fileno(), 0)
            machine += ",memory-backend=ram"; extra = [*extra, "-object", f"memory-backend-file,id=ram,share=on,size={memory}M,mem-path={self.dir}/ram",
                "-acpitable", f"sig=ROOM,data={self.dir}/room", "-boot", "menu=on,splash-time=60000"]
        if syscall: extra = [*extra, "-S", "-gdb", f"unix:{self.dir}/debug,server,nowait"]
        shutil.copytree(f"{HERE}/../esp", f"{self.dir}/esp")
        start = f"format=raw,file=fat:rw:{self.dir}/esp"
        if stick: start = f"if=none,id=stick,{start}"; extra = [*extra, "-device", "qemu-xhci", "-device", "usb-storage,drive=stick,bootindex=0"]
        self.process = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35,accel=" + (accel + ",kernel-irqchip=split" if accel == "kvm" else accel) + machine, "-cpu", cpu, "-m", str(memory),
            "-bios", FIRMWARE, "-drive", start, "-display", "none", "-net", "none",
            "-serial", f"unix:{self.dir}/serial,server,nowait", "-monitor", f"unix:{self.dir}/monitor,server,nowait", *extra])
        atexit.register(self.close) # also when a test ends early
        self.serial, self.monitor = self._connect("serial"), self._connect("monitor")
        self.arrived = queue.Queue(); threading.Thread(target=self._listen, daemon=True).start()
        if syscall: self._switch_on_syscall()
        if firmware: self._wait_for_tables(); firmware(self); self._go_on()
        out = self.until(r"start at once\.", limit=60); choose(self) if callable(choose) else self.send(choose + " ")
        self.banner = self.until(ready, limit=60)
    def _connect(self, name):
        for _ in range(200):
            try:
                s = socket.socket(socket.AF_UNIX); s.connect(f"{self.dir}/{name}"); s.settimeout(.05); return s
            except OSError: time.sleep(.05)
        raise RuntimeError("QEMU did not start")
    def _listen(self):
        """Read the serial port all the time. After about 300 letters that nobody reads, QEMU takes no
        more, and Cairn drops the rest rather than wait."""
        while True:
            try: data = self.serial.recv(65536)
            except socket.timeout: continue
            except OSError: data = b""
            self.arrived.put(data)
            if not data: return
    @contextlib.contextmanager
    def _debugger(self):
        "QEMU's debugger, as a function that asks it something. The computer stands still meanwhile."
        debug = self._connect("debug"); debug.settimeout(5)
        def ask(text):
            debug.sendall(f"${text}#{sum(text.encode()) % 256:02x}".encode()); answer = b""
            while not re.search(rb"\$[^#]*#..", answer): answer += debug.recv(4096)
            debug.sendall(b"+"); return re.search(rb"\$([^#]*)#", answer)[1].decode()
        try: yield ask; ask("D")
        finally: debug.close()
    def _switch_on_syscall(self):
        "Set the lowest bit of EFER, which is register 32 (hex 20) to QEMU's debugger, and let the computer start."
        with self._debugger() as ask:
            assert ask("P20=0100000000000000") == "OK" and ask("p20").startswith("01"), "QEMU's debugger refused"
    def _wait_for_tables(self):
        "Until the firmware has made its list of tables. Then `self.tables` has the place of each."
        end = time.time() + 60
        while time.time() < end:
            for m in re.finditer(b"XSDT", self.ram):
                size = struct.unpack_from("<I", self.ram, m.start() + 4)[0]
                if not 36 <= size <= 1024 or sum(self.ram[m.start():m.start() + size]) % 256: continue
                places = struct.unpack_from(f"<{(size - 36) // 8}Q", self.ram, m.start() + 36)
                self.tables = {self.ram[p:p + 4]: p for p in places if p < len(self.ram)}
                if {self.iommus, b"ROOM", b"MCFG"} <= set(self.tables): return self._wait_for_addresses()
            time.sleep(.1)
        raise RuntimeError("the firmware made no tables")
    def _wait_for_addresses(self):
        "The firmware gives devices their addresses at about the same time. It is done when nothing has changed for a second and a half."
        last, since, end = "", time.time(), time.time() + 30
        while time.time() < end:
            now = self.ask("info pci")
            if now != last: last, since = now, time.time()
            elif time.time() - since > 1.5: return
        raise RuntimeError("the firmware didn't finish with the devices")
    def _go_on(self):
        "End the firmware's wait. It misses a key that comes before it has started to look for one."
        for _ in range(40):
            self.keys("ret")
            if "<TIMEOUT>" not in self.until(r"BdsDxe: (loading|starting)", limit=1): return
        raise RuntimeError("the firmware didn't go on")
    def describe(self, parts):
        "Put these parts into the table about IOMMUs, in place of QEMU's own."
        old, new = self.tables[self.iommus], self.tables[b"ROOM"]; table = self.ram[old:old + 48] + b"".join(parts); assert len(table) <= 1060
        self.ram[new:new + len(table)] = table; struct.pack_into("<I", self.ram, new + 4, len(table)); self.ram[old:old + 4] = b"GONE"
    def poke(self, *writes):
        "Write to registers of devices: pairs of an address and bytes. The computer stands still meanwhile."
        self.ask(f"gdbserver unix:{self.dir}/debug,server,nowait")
        with self._debugger() as ask:
            assert ask("Qqemu.PhyMemMode:1") == "OK", "QEMU's debugger can't reach all memory"
            for at, data in writes: assert ask(f"M{at:x},{len(data):x}:{data.hex()}") == "OK", "QEMU's debugger refused"
        self.ask("gdbserver none")
    def crash(self, name):
        """Make a running app crash, whatever it is, at the next thing it does: its code in memory becomes
        instructions that the processor refuses. The kernel's own copy of the app, from which it is
        started again, stays whole. For a computer with at most 2 GB."""
        app = open(f"{HERE}/../target/x86_64-unknown-none/release/{name}", "rb").read()
        self.ask(f'pmemsave 0 {self.memory << 20} "{self.dir}/memory"') # without quotes, it would divide
        memory = open(f"{self.dir}/memory", "rb").read(); os.remove(f"{self.dir}/memory"); places = []
        table, count = struct.unpack_from("<Q", app, 32)[0], struct.unpack_from("<H", app, 56)[0]
        for kind, flags, offset, at, _, size, _, _ in struct.iter_unpack("<IIQQQQQQ", app[table:table + count * 56]):
            if kind != 1 or not flags & 1: continue
            # Its pages can be anywhere. In a copy of the whole file, the file's start comes before them.
            while size:
                part = app[offset:offset + min(size, 4096 - at % 4096)]
                found = [m.start() for m in re.finditer(re.escape(part), memory) if m.start() % 4096 == at % 4096
                         and memory[max(0, m.start() - offset):][:64] != app[:64]]
                assert len(found) == 1, f"{name} should be in memory once, not at {found}"
                places.append((found[0], len(part))); offset, at, size = offset + len(part), at + len(part), size - len(part)
        assert places, f"{name} has no code"
        self.ask(f"gdbserver unix:{self.dir}/debug,server,nowait")
        with self._debugger() as ask:
            assert ask("Qqemu.PhyMemMode:1") == "OK", "QEMU's debugger can't reach all memory"
            for start, size in places:
                bad = (b"\x0f\x0b" * 2048)[:size] # ud2
                for i in range(0, size, 1024): assert ask(f"M{start + i:x},{len(bad[i:i + 1024]):x}:{bad[i:i + 1024].hex()}") == "OK", "QEMU's debugger refused"
        self.ask("gdbserver none")
    def until(self, pattern=r"\r\n> $", limit=15):
        "Everything printed until `pattern` appears at the end."
        out, end = "", time.time() + limit
        while time.time() < end:
            try:
                data = self.arrived.get(timeout=.05)
                if not data: self.arrived.put(data); return out + "<ENDED>"
                out += data.decode("latin-1")
            except queue.Empty: pass
            if re.search(pattern, out): return out
        return out + "<TIMEOUT>"
    def send(self, text): self.serial.sendall(text.encode())
    def run(self, line, answer="", **k):
        "Type a command, and return what it printed."
        self.send(line + "\r" + answer); return self.until(**k).split("\n", 1)[-1].removesuffix("\r\n\r\n> ").removesuffix("\r\n> ").replace("\r", "")
    def command(self, text):
        self.monitor.sendall(text.encode() + b"\n"); time.sleep(.15)
        try: self.monitor.recv(65536)
        except socket.timeout: pass
    def ask(self, text):
        "Ask QEMU's monitor something."
        self.command(""); self.monitor.sendall(text.encode() + b"\n"); out = b""
        while not out.endswith(b"(qemu) "):
            try: out += self.monitor.recv(65536)
            except socket.timeout: pass
        return out.decode("latin-1")
    def keys(self, *names):
        "Press real keys, by QEMU's names."
        for n in names: self.command(f"sendkey {n} 30")
    def picture(self, path):
        from PIL import Image
        self.command(f"screendump {self.dir}/screen.ppm"); time.sleep(.6)
        Image.open(f"{self.dir}/screen.ppm").save(path)
    def colours(self, screen=""):
        "How many dots of each colour the screen has now."
        from collections import Counter
        self.command(f"screendump {self.dir}/screen.ppm {screen}"); time.sleep(.6)
        data = open(f"{self.dir}/screen.ppm", "rb").read(); dots = data[len(re.match(rb"P6\s+\d+\s+\d+\s+\d+\s", data)[0]):]
        return Counter(zip(dots[::3], dots[1::3], dots[2::3]))
    def letters(self):
        """What the screen shows, a string for each row. The serial port may get only a part of what an
        app draws in rows, so this reads the dots. A letter that isn't in the font is a `?`. Of letters
        that look the same, such as the Latin and the Greek A, it gives the first in the font."""
        font, self.twins = {}, {}
        for code, dots in re.findall(r"^    \(0x(\w+), \[(.*?)\]\)", open(f"{HERE}/../font/src/lib.rs", encoding="utf-8").read(), re.M):
            letter = chr(int(code, 16)); self.twins[ord(letter)] = font.setdefault(tuple(int(c, 16) for c in dots.split(", ")), letter)
        self.command(f"screendump {self.dir}/screen.ppm"); time.sleep(.3)
        data = open(f"{self.dir}/screen.ppm", "rb").read(); head = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", data)
        width, height, data = int(head[1]), int(head[2]), data[len(head[0]):]
        # As `scale` in terminal/src/display.rs and `app_area` in kernel/src/console.rs have it.
        size = min(max(1, min(6, height // 400)), max(1, width // 84 // 6)); w, h = 6 * size, 11 * size
        cols, rows = min(120, max(1, width // w - 4)), max(1, height // h - 2)
        left, top, empty = (width - cols * w) // 2, (height - rows * h) // 2, data[:3]
        def letter(col, row):
            def lit(x, y): at = 3 * ((top + row * h + y * size) * width + left + col * w + x * size); return data[at:at + 3] != empty
            shape = tuple(sum(lit(x, y) << y for y in range(11)) for x in range(5))
            return font.get(shape) or font.get(tuple(column ^ 0x1FE for column in shape), "?") # or under the cursor
        return ["".join(letter(col, row) for col in range(cols)).rstrip() for row in range(rows)]
    def look(self, text):
        "This text as `letters` gives it, after at least one call of that."
        return text.translate(self.twins)
    def shows(self, pattern, limit=8):
        "Wait until the screen shows this. Returns whether it did, and what it shows."
        end = time.time() + limit
        while True:
            last = time.time() > end; now = self.letters() # looking can take long itself, so the last look starts after the end
            if (found := bool(re.search(pattern, "\n".join(now), re.M))) or last: return found, "\n".join(now)
    def close(self):
        self.process.kill(); self.process.wait(); shutil.rmtree(self.dir, ignore_errors=True)
