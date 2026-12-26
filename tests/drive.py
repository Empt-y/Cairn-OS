"""Runs the system in QEMU and types at it. Set FIRMWARE if OVMF lives elsewhere, and
ACCEL=tcg to have QEMU imitate the processor instead of using the real one."""
import atexit, os, re, shutil, socket, subprocess, tempfile, time
HERE = os.path.dirname(os.path.abspath(__file__))
FIRMWARE = os.environ.get("FIRMWARE") or next((f for f in ("/usr/share/ovmf/OVMF.fd", "/usr/share/edk2/x64/OVMF.4m.fd") if os.path.exists(f)), "OVMF.fd")
ACCEL = os.environ.get("ACCEL") or ("kvm" if os.access("/dev/kvm", os.R_OK | os.W_OK) else "tcg")

class VM:
    def __init__(self, memory=128, cpu="max", extra=(), disk=None, iommu="aw-bits=48", syscall=False, machine="", accel=ACCEL, ready=r"\r\n> $", stick=False):
        """`disk` is an image file for a virtio drive. `iommu` holds its options, or is None to leave it out.
        `syscall` starts the computer with that instruction switched on, as some firmware may leave it.
        `stick` starts it from a USB stick instead of a disk.
        `machine` adds to QEMU's own list of options, and `ready` is what to wait for."""
        if iommu is not None: extra = [*extra, "-device", f"intel-iommu,intremap=on,{iommu}"]
        if disk: extra = [*extra, "-drive", f"if=none,id=disk,format=raw,file={disk}", "-device", "virtio-blk-pci,drive=disk,disable-legacy=on,iommu_platform=on"]
        self.dir = tempfile.mkdtemp()
        if syscall: extra = [*extra, "-S", "-gdb", f"unix:{self.dir}/debug,server,nowait"]
        shutil.copytree(f"{HERE}/../esp", f"{self.dir}/esp")
        start = f"format=raw,file=fat:rw:{self.dir}/esp"
        if stick: start = f"if=none,id=stick,{start}"; extra = [*extra, "-device", "qemu-xhci", "-device", "usb-storage,drive=stick,bootindex=0"]
        self.process = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35,accel=" + (accel + ",kernel-irqchip=split" if accel == "kvm" else accel) + machine, "-cpu", cpu, "-m", str(memory),
            "-bios", FIRMWARE, "-drive", start, "-display", "none", "-net", "none",
            "-serial", f"unix:{self.dir}/serial,server,nowait", "-monitor", f"unix:{self.dir}/monitor,server,nowait", *extra])
        atexit.register(self.close) # also when a test ends early
        self.serial, self.monitor = self._connect("serial"), self._connect("monitor")
        if syscall: self._switch_on_syscall()
        self.banner = self.until(ready, limit=60)
    def _connect(self, name):
        for _ in range(200):
            try:
                s = socket.socket(socket.AF_UNIX); s.connect(f"{self.dir}/{name}"); s.settimeout(.05); return s
            except OSError: time.sleep(.05)
        raise RuntimeError("QEMU did not start")
    def _switch_on_syscall(self):
        "Set the lowest bit of EFER, which is register 32 (hex 20) to QEMU's debugger, and let the computer start."
        debug = self._connect("debug"); debug.settimeout(5)
        def ask(text):
            debug.sendall(f"${text}#{sum(text.encode()) % 256:02x}".encode()); answer = b""
            while not re.search(rb"\$[^#]*#..", answer): answer += debug.recv(4096)
            debug.sendall(b"+"); return re.search(rb"\$([^#]*)#", answer)[1].decode()
        assert ask("P20=0100000000000000") == "OK" and ask("p20").startswith("01"), "QEMU's debugger refused"
        ask("D"); debug.close()
    def until(self, pattern=r"\r\n> $", limit=15):
        "Everything printed until `pattern` appears at the end."
        out, end = "", time.time() + limit
        while time.time() < end:
            try:
                data = self.serial.recv(65536)
                if not data: return out + "<ENDED>"
                out += data.decode("latin-1")
            except socket.timeout: pass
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
        app draws in rows, so this reads the dots. A letter that isn't in the font is a `?`."""
        dots = open(f"{HERE}/../kernel/src/font.rs").read().split("const DOTS", 1)[1]
        font = {tuple(int(c, 16) for c in letter.split(",")): chr(32 + i) for i, letter in enumerate(re.findall(r"\[(0x[^\]]*)\]", dots))}
        self.command(f"screendump {self.dir}/screen.ppm"); time.sleep(.3)
        data = open(f"{self.dir}/screen.ppm", "rb").read(); head = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", data)
        width, height, data = int(head[1]), int(head[2]), data[len(head[0]):]
        # As `scale` in terminal/src/display.rs and `app_area` in kernel/src/console.rs have it.
        size = min(max(1, min(6, height // 400)), max(1, width // 84 // 6)); w, h = 6 * size, 11 * size
        cols, rows = min(120, max(1, width // w - 4)), max(1, height // h - 2)
        left, top, empty = (width - cols * w) // 2, (height - rows * h) // 2, data[:3]
        def letter(col, row):
            def lit(x, y): at = 3 * ((top + row * h + y * size) * width + left + col * w + x * size); return data[at:at + 3] != empty
            shape = [[lit(x, y) for y in range(11)] for x in range(5)]
            if all(column[1] for column in shape): shape = [[dot != (1 <= y < 9) for y, dot in enumerate(column)] for column in shape] # the cursor
            return font.get(tuple(sum(column[2 + bit] << bit for bit in range(8)) for column in shape), "?")
        return ["".join(letter(col, row) for col in range(cols)).rstrip() for row in range(rows)]
    def shows(self, pattern, limit=8):
        "Wait until the screen shows this. Returns whether it did, and what it shows."
        end = time.time() + limit
        while True:
            now = self.letters()
            if (found := bool(re.search(pattern, "\n".join(now), re.M))) or time.time() > end: return found, "\n".join(now)
    def close(self):
        self.process.kill(); self.process.wait(); shutil.rmtree(self.dir, ignore_errors=True)
