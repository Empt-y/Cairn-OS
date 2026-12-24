//! From the firmware to the kernel. The kernel is itself a UEFI program: it
//! asks for what it needs, dismisses the firmware, and carries on alone.
use crate::{cpu, devices, iommu, memory, space::{KernelAccess, KernelMap}, Framebuffer, Global};
use core::ffi::c_void;

/// What the kernel starts with.
pub struct Machine { pub screen: Option<Framebuffer> }

const STACK_BYTES: u64 = 128 << 10;
const MAP_BYTES: usize = 64 << 10;

#[repr(C, align(4096))]
struct KernelStack([u8; STACK_BYTES as usize + 4096]);
#[repr(C, align(16))]
struct MapBuffer([u8; MAP_BYTES]);
static STACK: Global<KernelStack> = Global::new(KernelStack([0; STACK_BYTES as usize + 4096]));
static MAP: Global<MapBuffer> = Global::new(MapBuffer([0; MAP_BYTES]));
static SCREEN: Global<Option<Screen>> = Global::new(None);

#[derive(Clone, Copy)]
struct Screen { base: u64, bytes: u64, width: u32, height: u32, stride: u32, format: u32 }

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
    type Locate = unsafe extern "efiapi" fn(*const [u8; 16], *const c_void, *mut *const c_void) -> usize;

    // SAFETY: the firmware passes valid tables, laid out as the specification says.
    unsafe {
        let runtime: *const c_void = field(system, 88);
        let boot: *const c_void = field(system, 96);
        devices::set_reset(field(runtime, 104));
        field::<Watchdog>(boot, 256)(0, 0, 0, core::ptr::null());

        // 9042a9de-23dc-4a38-96fb-7aded080516a: the screen
        const GRAPHICS: [u8; 16] =
            [0xde, 0xa9, 0x42, 0x90, 0xdc, 0x23, 0x38, 0x4a, 0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a];
        let mut graphics = core::ptr::null();
        if field::<Locate>(boot, 320)(&GRAPHICS, core::ptr::null(), &mut graphics) == 0 {
            let mode: *const c_void = field(graphics, 24);
            let info: *const c_void = field(mode, 8);
            let screen = Screen {
                base: field(mode, 24), bytes: field::<usize>(mode, 32) as u64,
                width: field(info, 4), height: field(info, 8), format: field(info, 12), stride: field(info, 32),
            };
            let fits = screen.stride as u64 * screen.height as u64 * 4 <= screen.bytes && screen.width <= screen.stride;
            if screen.format <= 1 && fits {
                SCREEN.with(|s| *s = Some(screen));
            }
        }
        // 8868e871-e4f1-11d3-bc22-0080c73c8881: the ACPI tables
        const ACPI: [u8; 16] =
            [0x71, 0xe8, 0x68, 0x88, 0xf1, 0xe4, 0xd3, 0x11, 0xbc, 0x22, 0x00, 0x80, 0xc7, 0x3c, 0x88, 0x81];
        let list: *const c_void = field(system, 112);
        for i in 0..field::<usize>(system, 104) {
            if field::<[u8; 16]>(list, i * 24) == ACPI {
                TABLES.with(|t| *t = field(list, i * 24 + 16));
            }
        }
        let stall: Stall = field(boot, 248);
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
            return 1;
        }
        core::arch::asm!("cli");
        start(core::slice::from_raw_parts(buffer, bytes), stride, apic)
    }
}

#[derive(Clone, Copy)]
struct Region { kind: u32, start: u64, end: u64, runtime: bool }
/// The firmware's ACPI root pointer, and then the IOMMU that it led to.
static TABLES: Global<u64> = Global::new(0);
static IOMMU: Global<Option<iommu::Found>> = Global::new(None);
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
    // SAFETY: the firmware says so, and its own tables map all of it.
    unsafe { memory::init(unused) };

    let mut tables = KernelMap::new();
    for r in regions.clone().filter(|r| r.runtime || matches!(r.kind, 1..=7 | 9 | 10)) {
        tables.add(r.start, r.end);
    }
    for r in regions.filter(|r| r.kind == 5) {
        tables.protect(r.start, r.end, KernelAccess::Read); // until `wake_firmware`
    }
    let screen = SCREEN.with(|s| s.take());
    if let Some(s) = screen {
        tables.add(s.base, s.base + s.bytes);
    }
    tables.protect(apic, apic + 4096, KernelAccess::Device);
    // SAFETY: the firmware's own pointer; its tables are still mapped.
    let iommu = unsafe { iommu::find(TABLES.with(|t| *t) as *const c_void) };
    if let Some(found) = &iommu {
        tables.protect(found.base, found.base + 4096, KernelAccess::Device);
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
    cpu::enable_no_execute();
    // SAFETY: the new tables map all RAM at the same addresses, this code and
    // the current stack included.
    unsafe { cpu::write_cr3(tables.finish()) };
    SCREEN.with(|s| *s = screen);
    // SAFETY: once, on the final tables, interrupts off. The stack is unused.
    unsafe {
        devices::init();
        cpu::init();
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
    }));
}

extern "sysv64" fn enter_kernel() -> ! {
    // Nothing uses the firmware's own memory now: we left its stack and tables.
    let (bytes, stride) = LAYOUT.with(|l| *l);
    MAP.with(|m| {
        let old = regions(&m.0[..bytes], stride).filter(|r| matches!(r.kind, 3 | 4) && !r.runtime && r.start >= 1 << 20);
        // SAFETY: UEFI 2.10, table 7.6: boot services memory is free after ExitBootServices.
        unsafe { memory::reclaim(old.map(|r| (r.start, r.end))) }
    });
    if let Some(found) = IOMMU.with(|i| i.take()) {
        // SAFETY: mapped as device memory above, and `take` makes it happen once.
        unsafe { iommu::init(found) };
    }
    let screen = SCREEN.with(|s| s.take()).map(|s| {
        // SAFETY: the firmware's framebuffer, mapped above. `take` gives it out once.
        unsafe { Framebuffer::new(s.base, s.width as usize, s.height as usize, s.stride as usize, s.format == 1) }
    });
    kernel_main(Machine { screen })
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
