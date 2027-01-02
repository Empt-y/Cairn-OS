//! From the firmware to the kernel. The kernel is itself a UEFI program: it
//! asks for what it needs, dismisses the firmware, and carries on alone.
use crate::{cpu, devices, iommu::{self, Held}, memory, space::{KernelAccess, KernelMap}, Framebuffer, Global};
use core::{ffi::c_void, sync::atomic::{AtomicU64, Ordering::Relaxed}};

/// What the kernel starts with.
pub struct Machine { pub screen: Option<Framebuffer> }

const STACK_BYTES: u64 = 128 << 10;
const MAP_BYTES: usize = 64 << 10;
/// In pages: 512 MB. With this much, the firmware's own memory isn't missed.
const PLENTY: usize = 128 << 10;

#[repr(C, align(4096))]
struct KernelStack([u8; STACK_BYTES as usize + 4096]);
#[repr(C, align(16))]
struct MapBuffer([u8; MAP_BYTES]);
static STACK: Global<KernelStack> = Global::new(KernelStack([0; STACK_BYTES as usize + 4096]));
static MAP: Global<MapBuffer> = Global::new(MapBuffer([0; MAP_BYTES]));
/// The screens that the firmware has set up, as `[base, width | height << 32, stride | format << 32]`.
/// A PC with two graphics chips can have several, and only one of them may be lit, so all show
/// the same. They stay readable for when the kernel has stopped and says why.
static SCREENS: [[AtomicU64; 3]; 4] = [const { [const { AtomicU64::new(0) }; 3] }; 4];
struct Screen { base: u64, width: u32, height: u32, stride: u32, format: u32 }
fn screens() -> impl Iterator<Item = Screen> {
    SCREENS.iter().map(|s| s.each_ref().map(|n| n.load(Relaxed))).filter(|s| s[0] != 0).map(|[base, size, rest]| Screen {
        base, width: size as u32, height: (size >> 32) as u32, stride: rest as u32, format: (rest >> 32) as u32,
    })
}
impl Screen {
    fn end(&self) -> u64 {
        self.base + self.stride as u64 * self.height as u64 * 4
    }
}
/// The screen, whoever else has it. Only for when the kernel has stopped and says why.
pub fn screen_for_last_words() -> Option<Framebuffer> {
    // SAFETY: the firmware's framebuffers, which its map and every one of ours has. Another
    // `Framebuffer` for them can exist, but they are only written to, and one CPU does that.
    unsafe { Framebuffer::new(screens().map(|s| (s.base, s.width as usize, s.height as usize, s.stride as usize, s.format == 1))) }
}

/// A small block at the top left for each step of the start that was reached. Until the kernel
/// can say what went wrong, this is all there is to see how far it got.
fn mark(step: usize, color: u32) {
    if let Some(mut screen) = screen_for_last_words() {
        (8..24).for_each(|y| screen.draw(8 + step * 24, y, &[color; 16]));
        screen.flush();
    }
}
/// What was chosen at the start, for when the last one went wrong. Every choice is made with the firmware's own
/// keyboard, and holds until the computer starts again. So nobody has to change the firmware's settings for it.
#[derive(Clone, Copy)]
pub struct Choices {
    /// The graphics chips may reach all memory, as before the start.
    pub graphics: bool,
    /// USB stays with the firmware.
    pub usb: bool,
    /// The IOMMU stays as it is.
    pub iommu: bool,
}
static CHOICES: Global<Choices> = Global::new(Choices { graphics: false, usb: false, iommu: false });
pub fn choices() -> Choices {
    CHOICES.with(|c| *c)
}
const QUESTION: &str = "\r\n\r\nCairn is about to start. If something went wrong the last time, press a key now:\r\n\r\n\
    \x20 P  if the picture went dark\r\n\
    \x20 K  if typing did nothing\r\n\
    \x20 V  if it stopped before the sixth block\r\n\r\n\
    Otherwise just wait, or press Space to start at once.\r\n";
/// How many times 20 ms the question stays, counted from the last key.
const PATIENCE: usize = 200;

/// Show plain text through the firmware.
/// # Safety
/// `system` must be the firmware's table, and the firmware still there.
unsafe fn print(system: *const c_void, text: &str) {
    type Print = unsafe extern "efiapi" fn(*const c_void, *const u16) -> usize;
    // SAFETY: by our contract. Each piece ends with a zero.
    unsafe {
        let out: *const c_void = field(system, 64);
        if out.is_null() {
            return;
        }
        for piece in text.as_bytes().chunks(63) {
            let mut wide = [0; 64];
            wide.iter_mut().zip(piece).for_each(|(to, from)| *to = *from as u16);
            field::<Print>(out, 8)(out, wide.as_ptr());
        }
    }
}
/// Ask what to do differently this time. It has to come before anything that could go wrong, and while the
/// firmware's clock still runs, without which it wouldn't look at a keyboard on USB.
/// # Safety
/// As for `print`. `stall` is the firmware's.
unsafe fn ask(system: *const c_void, stall: unsafe extern "efiapi" fn(usize) -> usize) {
    type Read = unsafe extern "efiapi" fn(*const c_void, *mut [u16; 2]) -> usize;
    // SAFETY: by our contract.
    unsafe {
        let keys: *const c_void = field(system, 48);
        if keys.is_null() {
            return;
        }
        let read = || {
            let mut key = [0; 2];
            (field::<Read>(keys, 8)(keys, &mut key) == 0).then_some(key[1])
        };
        // Whatever was pressed in the firmware's menu isn't an answer.
        for _ in 0..100 {
            if read().is_none() { break }
        }
        print(system, QUESTION);
        let mut left = PATIENCE;
        while left > 0 {
            let Some(key) = read() else {
                stall(20_000);
                left -= 1;
                continue;
            };
            let said = CHOICES.with(|c| match u8::try_from(key).unwrap_or(0).to_ascii_uppercase() {
                b'P' => { c.graphics = true; "P: the graphics chip may use all memory this time.\r\n" }
                b'K' => { c.usb = true; "K: the firmware keeps the keyboard this time.\r\n" }
                b'V' => { c.iommu = true; "V: devices aren't held back this time.\r\n" }
                b' ' => { left = 0; "" }
                _ => "",
            });
            if !said.is_empty() {
                left = PATIENCE;
                print(system, said);
            }
        }
    }
}

const REACHED: u32 = 0xF2C46D;
const FAILED: u32 = 0xE05050;

unsafe extern "C" {
    static __ImageBase: u8;
}
unsafe extern "Rust" {
    safe fn kernel_main(machine: Machine) -> !;
}

/// Reads a field of a firmware table.
/// # Safety
/// `table + offset` must hold a T.
unsafe fn field<T: Copy>(table: *const c_void, offset: usize) -> T {
    // SAFETY: by our contract.
    unsafe { table.byte_add(offset).cast::<T>().read_unaligned() }
}

/// Where the firmware starts us. Offsets are from the UEFI specification 2.10,
/// chapters 4, 7, 8 and 12.
/// # Safety
/// Only the firmware may call this.
#[no_mangle]
unsafe extern "efiapi" fn efi_main(image: *const c_void, system: *const c_void) -> usize {
    type GetMemoryMap = unsafe extern "efiapi" fn(*mut usize, *mut u8, *mut usize, *mut usize, *mut u32) -> usize;
    type Exit = unsafe extern "efiapi" fn(*const c_void, usize) -> usize;
    type Stall = unsafe extern "efiapi" fn(usize) -> usize;
    type Watchdog = unsafe extern "efiapi" fn(usize, u64, usize, *const u16) -> usize;
    type Handles = unsafe extern "efiapi" fn(u32, *const [u8; 16], *const c_void, *mut usize, *mut *const *const c_void) -> usize;
    type Protocol = unsafe extern "efiapi" fn(*const c_void, *const [u8; 16], *mut *const c_void) -> usize;
    type Clear = unsafe extern "efiapi" fn(*const c_void) -> usize;

    // SAFETY: the firmware passes valid tables, laid out as the specification says.
    unsafe {
        let runtime: *const c_void = field(system, 88);
        let boot: *const c_void = field(system, 96);
        devices::set_reset(field(runtime, 104));
        field::<Watchdog>(boot, 256)(0, 0, 0, core::ptr::null());

        // 9042a9de-23dc-4a38-96fb-7aded080516a: the screen
        const GRAPHICS: [u8; 16] =
            [0xde, 0xa9, 0x42, 0x90, 0xdc, 0x23, 0x38, 0x4a, 0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a];
        let (mut count, mut handles) = (0, core::ptr::null());
        if field::<Handles>(boot, 312)(2, &GRAPHICS, core::ptr::null(), &mut count, &mut handles) != 0 {
            count = 0;
        }
        let mut free = SCREENS.iter();
        for i in 0..count {
            let mut graphics = core::ptr::null();
            if field::<Protocol>(boot, 152)(*handles.add(i), &GRAPHICS, &mut graphics) != 0 {
                continue;
            }
            let mode: *const c_void = field(graphics, 24);
            if mode.is_null() || field::<*const c_void>(mode, 8).is_null() {
                continue;
            }
            let info: *const c_void = field(mode, 8);
            let (base, bytes) = (field::<u64>(mode, 24), field::<usize>(mode, 32) as u64);
            let [width, height, format, stride] = [4, 8, 12, 32].map(|at| field::<u32>(info, at));
            // Formats 0 and 1 have 32 bits for each dot. Others can't be drawn on directly.
            let fits = width > 0 && height > 0 && width <= stride && stride as u64 * height as u64 * 4 <= bytes;
            if format > 1 || base == 0 || !fits || screens().any(|s| s.base == base) {
                continue;
            }
            let Some(place) = free.next() else { break };
            for (to, n) in place.iter().zip([base, width as u64 | (height as u64) << 32, stride as u64 | (format as u64) << 32]) {
                to.store(n, Relaxed);
            }
        }
        let out: *const c_void = field(system, 64);
        if !out.is_null() {
            field::<Clear>(out, 48)(out);
        }
        if screens().next().is_none() {
            print(system, "Cairn can't draw on this screen, and goes on without it.\r\n");
        }
        let stall: Stall = field(boot, 248);
        ask(system, stall);
        cpu::check();
        mark(0, REACHED);
        // 8868e871-e4f1-11d3-bc22-0080c73c8881: the ACPI tables
        const ACPI: [u8; 16] =
            [0x71, 0xe8, 0x68, 0x88, 0xf1, 0xe4, 0xd3, 0x11, 0xbc, 0x22, 0x00, 0x80, 0xc7, 0x3c, 0x88, 0x81];
        let list: *const c_void = field(system, 112);
        for i in 0..field::<usize>(system, 104) {
            if field::<[u8; 16]>(list, i * 24) == ACPI {
                TABLES.with(|t| *t = field(list, i * 24 + 16));
            }
        }
        let apic = cpu::measure_timer(|| {
            stall(10_000);
        });

        // Dismiss the firmware. The map can change between the two calls, so retry.
        let get_map: GetMemoryMap = field(boot, 56);
        let exit: Exit = field(boot, 232);
        let (mut bytes, mut key, mut stride, mut version) = (0, 0, 0, 0);
        let buffer = MAP.with(|m| m.0.as_mut_ptr());
        let left = (0..8).any(|_| {
            bytes = MAP_BYTES;
            get_map(&mut bytes, buffer, &mut key, &mut stride, &mut version) == 0 && exit(image, key) == 0
        });
        if !left {
            // Part of the firmware may be gone by now, so there is no way back either.
            mark(1, FAILED);
            cpu::halt();
        }
        core::arch::asm!("cli");
        mark(1, REACHED);
        start(core::slice::from_raw_parts(buffer, bytes), stride, apic)
    }
}

#[derive(Clone, Copy)]
struct Region { kind: u32, start: u64, end: u64, runtime: bool }
/// The firmware's ACPI root pointer, and then the IOMMU that it led to.
static TABLES: Global<u64> = Global::new(0);
static IOMMU: Global<Option<iommu::Found>> = Global::new(None);
/// Memory that devices of the firmware's still need, in order and with gaps between. Nobody else
/// gets it. Empty places are at the end.
static KEPT: Global<[(u64, u64); 64]> = Global::new([NOTHING; 64]);
const NOTHING: (u64, u64) = (u64::MAX, u64::MAX);
/// Put these in order and join those that touch. If there are too many, the last are left out.
fn in_order(all: impl Iterator<Item = (u64, u64)>, to: &mut [(u64, u64); 64]) {
    to.iter_mut().zip(all).for_each(|(to, r)| *to = r);
    to.sort_unstable();
    let mut last = 0;
    for i in 1..to.len() {
        let r = core::mem::replace(&mut to[i], NOTHING);
        if r.0 <= to[last].1 && r != NOTHING {
            to[last].1 = to[last].1.max(r.1);
        } else if r != NOTHING {
            last += 1;
            to[last] = r;
        }
    }
}
/// Size and stride of the memory map in MAP.
static LAYOUT: Global<(usize, usize)> = Global::new((0, 0));

fn regions(map: &[u8], stride: usize) -> impl Iterator<Item = Region> + Clone + '_ {
    let number = |d: &[u8], at: usize| u64::from_le_bytes(d[at..at + 8].try_into().unwrap_or([0; 8]));
    map.chunks_exact(stride).map(move |d| {
        let start = number(d, 8);
        Region { kind: number(d, 0) as u32, start, end: start + number(d, 24) * 4096, runtime: number(d, 32) >> 63 == 1 }
    })
}

/// # Safety
/// Call once, after the firmware has gone, with its last memory map.
unsafe fn start(map: &[u8], stride: usize, apic: u64) -> ! {
    LAYOUT.with(|l| *l = (map.len(), stride));
    let regions = regions(map, stride);
    // Type 7 is memory nobody uses. Leave out the first megabyte, which old
    // hardware conventions still touch.
    let unused = regions.clone().filter(|r| r.kind == 7 && r.end > 1 << 20).map(|r| (r.start.max(1 << 20), r.end));
    // SAFETY: the firmware's own pointer. Its tables stay mapped until `write_cr3` below.
    let devices = unsafe { iommu::Description::open(TABLES.with(|t| *t) as *const c_void) };
    let kept = KEPT.with(|k| {
        // If the kernel itself lies there, the firmware is wrong, and the device doesn't get it.
        let ours = |m: &(u64, u64)| regions.clone().any(|r| matches!(r.kind, 1 | 2) && r.start < m.1 && m.0 < r.end);
        in_order(devices.iter().flat_map(|d| d.kept()).filter(|m| !ours(m)), k);
        *k
    });
    let unused = unused.flat_map(|r| memory::without(r, &kept));
    // SAFETY: the firmware says so, and its own tables map all of it.
    unsafe { memory::init(unused) };

    let mut tables = KernelMap::new();
    for r in regions.clone().filter(|r| r.runtime || matches!(r.kind, 1..=7 | 9 | 10)) {
        tables.add(r.start, r.end);
    }
    for r in regions.clone().filter(|r| r.kind == 5) {
        tables.protect(r.start, r.end, KernelAccess::Read); // until `wake_firmware`
    }
    for s in screens() {
        tables.protect(s.base, s.end(), KernelAccess::Screen);
    }
    tables.protect(apic, apic + 4096, KernelAccess::Device);
    // Devices only get what was set apart above.
    let iommu = devices.and_then(|d| d.find(|start, end| kept.iter().any(|k| k.0 <= start && end <= k.1)));
    for (start, end) in iommu.iter().flat_map(|found| found.registers()) {
        tables.protect(start, end, KernelAccess::Device);
    }
    IOMMU.with(|i| *i = iommu);
    tables.protect(0, 4096, KernelAccess::None); // null pointers fault
    let mut gate = KernelMap::new();
    protect_image(&mut tables, &mut gate);
    let (start, end) = cpu::gate();
    gate.protect(start, end, KernelAccess::Write);
    gate.finish_gate();
    let stack = STACK.with(|s| s as *mut _ as u64);
    tables.protect(stack, stack + 4096, KernelAccess::None); // overflow faults
    tables.prepare_firmware();
    cpu::enable_no_execute();
    cpu::allow_write_combining();
    cpu::leave_shadow_stack();
    // SAFETY: the new tables map all RAM at the same addresses, this code and
    // the current stack included.
    unsafe { cpu::write_cr3(tables.finish()) };
    mark(2, REACHED);
    // SAFETY: once, on the final tables, interrupts off. The stack is unused.
    unsafe {
        devices::init();
        mark(3, REACHED);
        cpu::init();
        mark(4, REACHED);
        cpu::switch_stack(stack + 4096 + STACK_BYTES, enter_kernel)
    }
}

/// Let the firmware's code run, for turning the computer off. It is both writable and
/// executable then, as the firmware may expect, so it is asleep until that moment.
pub(crate) fn wake_firmware() {
    let (bytes, stride) = LAYOUT.with(|l| *l);
    // It takes no memory, since `start` has set these pages apart already.
    MAP.with(|m| KernelMap::change(|tables| {
        for r in regions(&m.0[..bytes], stride).filter(|r| r.kind == 5) {
            tables.protect(r.start, r.end, KernelAccess::Firmware);
        }
        tables.wake_firmware();
    }));
}

extern "sysv64" fn enter_kernel() -> ! {
    // From here on, no device can touch memory, but for what the firmware says it still needs. If
    // it forgot the chip that shows the picture, that goes dark now, just after the last mark.
    let chosen = choices();
    let found = IOMMU.with(|i| i.take()).filter(|_| !chosen.iommu);
    // SAFETY: mapped as device memory above, and `take` makes it happen once.
    let held = found.map_or(Held::None, |found| unsafe { iommu::init(found, chosen.graphics) });
    mark(5, REACHED);
    // The firmware's own memory is unused now: we left its stack and tables. But it should have
    // stopped all of its devices, and not every firmware does. So while they can still reach
    // memory, use that only if there is little else.
    if held == Held::All || memory::free_frames() < PLENTY {
        let (bytes, stride) = LAYOUT.with(|l| *l);
        let kept = KEPT.with(|k| *k);
        MAP.with(|m| {
            let old = regions(&m.0[..bytes], stride).filter(|r| matches!(r.kind, 3 | 4) && !r.runtime && r.start >= 1 << 20);
            // SAFETY: UEFI 2.10, table 7.6: boot services memory is free after ExitBootServices.
            unsafe { memory::reclaim(old.flat_map(|r| memory::without((r.start, r.end), &kept))) }
        });
    }
    kernel_main(Machine { screen: screen_for_last_words() })
}

/// Give each section of the kernel only the access it needs: code can't be
/// written, and data can't be executed. The section `.gate` goes in containers' maps too.
fn protect_image(tables: &mut KernelMap, gate: &mut KernelMap) {
    let base = &raw const __ImageBase as u64;
    // SAFETY: the firmware loaded our own headers there, in the PE format.
    unsafe {
        let at = |offset: u64| (base + offset) as *const c_void;
        let header = field::<u32>(at(0x3C), 0) as u64;
        let count = field::<u16>(at(header), 6) as u64;
        let sections = header + 24 + field::<u16>(at(header), 20) as u64;
        tables.protect(base, base + 4096, KernelAccess::Read);
        for i in 0..count {
            let section = at(sections + i * 40);
            let start = base + field::<u32>(section, 12) as u64;
            let flags = field::<u32>(section, 36);
            let end = start + field::<u32>(section, 8) as u64;
            if &field::<[u8; 8]>(section, 0) == b".gate\0\0\0" {
                gate.protect(start, end, KernelAccess::Execute);
            }
            tables.protect(start, end, match flags {
                f if f & 0x2000_0000 != 0 => KernelAccess::Execute,
                f if f & 0x8000_0000 != 0 => KernelAccess::Write,
                _ => KernelAccess::Read,
            });
        }
    }
}
