//! Running containers, and everything that brings the CPU back to the kernel.
use crate::{space, Space};
use core::arch::{asm, naked_asm};
use core::cell::UnsafeCell;
use core::mem::offset_of;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

pub const TICKS_PER_SECOND: u64 = 100;
static TICKS: AtomicU64 = AtomicU64::new(0);
pub fn ticks() -> u64 {
    TICKS.load(Relaxed)
}

/// The processor's own clock, which also runs while ticks are lost.
pub fn cycles() -> u64 {
    // SAFETY: every 64-bit processor has it.
    unsafe { core::arch::x86_64::_rdtsc() }
}
static CYCLES_PER_MS: AtomicU64 = AtomicU64::new(1);
/// As measured at the start; never 0.
pub fn cycles_per_ms() -> u64 {
    CYCLES_PER_MS.load(Relaxed)
}

/// An app's registers while it isn't running. The CPU and the entry code push
/// them straight into this struct, so the order is fixed.
#[repr(C, align(16))]
#[derive(Default)]
pub struct Context {
    r15: u64, r14: u64, r13: u64, r12: u64, r11: u64, r10: u64, r9: u64, r8: u64,
    rbp: u64, rdi: u64, rsi: u64, rdx: u64, rcx: u64, rbx: u64, rax: u64,
    vector: u64, error: u64,
    rip: u64, cs: u64, rflags: u64, rsp: u64, ss: u64,
}
impl Context {
    pub fn new(start: u64, stack: u64) -> Self {
        // Interrupts on, everything else off, lowest privilege.
        Context { rip: start, rsp: stack, cs: USER_CODE | 3, ss: USER_DATA | 3, rflags: 0x202, ..Default::default() }
    }
    /// The answer to a request.
    pub fn set_answer(&mut self, parts: [u64; 4]) {
        [self.rax, self.rdi, self.rsi, self.rdx] = parts;
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Fault { Read(u64), Write(u64), Execute(u64), Privileged, BadInstruction, Other(u64) }
pub enum Trap {
    /// The app's turn is over.
    Timer,
    Call { number: u64, args: [u64; 6] },
    Fault(Fault),
}

/// All that a container's map has of the kernel: what the processor needs to come back, and
/// these few pages of code, `.gate`. So even a processor that lets apps peek at what they
/// may not use, as those with Meltdown do, has nothing of the kernel's or of another app's
/// to show. Entering and leaving switches between the maps.
#[repr(C, align(4096))]
struct Gate {
    interrupts: [[u64; 2]; 256],
    /// The registers of the app that runs. The processor pushes them here.
    context: Context,
    kernel_root: u64,
    app_root: u64,
    /// Where the kernel's stack was when it let the app run.
    kernel_stack: u64,
    segments: [u64; 7],
    task: Tss,
    /// For faults that can strike anywhere, until they are on the kernel's map.
    emergency: Stack<1024>,
}
/// Where it is, from start to end.
pub(crate) fn gate() -> (u64, u64) {
    let start = GATE.0.get() as u64;
    (start, start + size_of::<Gate>() as u64)
}

/// Let a container run until it asks for something, breaks a rule, or its
/// turn ends.
pub fn run(context: &mut Context, space: &Space) -> Trap {
    // SAFETY: the registers were built by `Context::new` or saved by the CPU, so they are
    // user mode's. `space` maps the gate as every space does, and nobody else uses it now.
    unsafe {
        let gate = GATE.0.get();
        core::mem::swap(&mut (*gate).context, context);
        (*gate).app_root = space.root();
        enter();
        core::mem::swap(&mut (*gate).context, context);
    }
    match context.vector {
        TIMER => {
            on_timer();
            Trap::Timer
        }
        CALL => Trap::Call { number: context.rax, args: [context.rdi, context.rsi, context.rdx, context.r10, context.r8, context.r9] },
        SPURIOUS => Trap::Timer,
        STRAY => {
            apic_write(0xB0, 0);
            Trap::Timer
        }
        14 => {
            let at: u64;
            // SAFETY: reads which address faulted.
            unsafe { asm!("mov {}, cr2", out(reg) at, options(nomem, nostack, preserves_flags)) };
            Trap::Fault(match context.error {
                e if e & 16 != 0 => Fault::Execute(at),
                e if e & 2 != 0 => Fault::Write(at),
                _ => Fault::Read(at),
            })
        }
        13 => Trap::Fault(Fault::Privileged),
        6 | 7 => Trap::Fault(Fault::BadInstruction),
        other => Trap::Fault(Fault::Other(other)),
    }
}

/// Sleep until the next tick.
pub fn idle() {
    // SAFETY: only the timer and stray interrupts can come. What handles them counts a tick and
    // tells the interrupt controller, and touches nothing else. It may use the stack below us,
    // since this target has no red zone.
    unsafe { asm!("sti", "hlt", "cli", options(nostack)) }
}

fn on_timer() {
    TICKS.fetch_add(1, Relaxed);
    apic_write(0xB0, 0);
}

/// Do nothing, for good.
pub fn halt() -> ! {
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst); // the last dots reach the screen
    loop {
        // SAFETY: with interrupts off, only events that stop the computer anyway can wake it.
        unsafe { asm!("cli", "hlt", options(nostack)) }
    }
}

/// Unpredictable enough to hide where things are in memory. Not for keys.
pub fn random() -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let mut hardware = 0u64;
    // SAFETY: RDRAND is only used if the CPU has it. RDTSC always exists.
    let time = unsafe {
        if core::arch::x86_64::__cpuid(1).ecx & 1 << 30 != 0 {
            asm!("rdrand {}", out(reg) hardware, options(nomem, nostack));
        }
        core::arch::x86_64::_rdtsc()
    };
    let mut x = STATE.load(Relaxed) ^ time.rotate_left(32) ^ hardware;
    x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    STATE.store(x, Relaxed);
    x
}

// ---- Tables the CPU reads --------------------------------------------------

const KERNEL_CODE: u64 = 0x08;
const USER_DATA: u64 = 0x18;
const USER_CODE: u64 = 0x20;
/// The highest but one. Interrupts with a higher number go first, so whatever the firmware
/// left can't hold up the clock.
const TIMER: u64 = 254;
const CALL: u64 = 0x80;
const SPURIOUS: u64 = 255;
const STRAY: u64 = 33;

struct Shared<T>(UnsafeCell<T>);
// SAFETY: one CPU; set up once, then only `run` changes them, with interrupts off.
unsafe impl<T> Sync for Shared<T> {}

#[repr(C, packed(4))]
struct Tss { _a: u32, rsp0: u64, _b: [u64; 3], ist: [u64; 7], _c: [u32; 2], _d: u16, io_map: u16 }
#[repr(C, align(16))]
struct Stack<const N: usize>([u8; N]);

static GATE: Shared<Gate> = Shared(UnsafeCell::new(Gate {
    interrupts: [[0; 2]; 256],
    context: Context {
        r15: 0, r14: 0, r13: 0, r12: 0, r11: 0, r10: 0, r9: 0, r8: 0, rbp: 0, rdi: 0, rsi: 0, rdx: 0, rcx: 0, rbx: 0, rax: 0,
        vector: 0, error: 0, rip: 0, cs: 0, rflags: 0, rsp: 0, ss: 0,
    },
    kernel_root: 0,
    app_root: 0,
    kernel_stack: 0,
    segments: [0, 0x00AF_9A00_0000_FFFF, 0x00CF_9200_0000_FFFF, 0x00CF_F200_0000_FFFF, 0x00AF_FA00_0000_FFFF, 0, 0],
    task: Tss {
        _a: 0, rsp0: 0, _b: [0; 3], ist: [0; 7], _c: [0; 2], _d: 0,
        io_map: 104, // past the end: apps may touch no I/O port
    },
    emergency: Stack([0; 1024]),
}));
/// For telling what happened when even the kernel's stack may be broken.
static EMERGENCY: Shared<Stack<16384>> = Shared(UnsafeCell::new(Stack([0; 16384])));
static APIC: AtomicU64 = AtomicU64::new(0);
/// Whether its registers are reached as the processor's own, and not through memory.
static X2APIC: AtomicBool = AtomicBool::new(false);
static APIC_COUNT: AtomicU32 = AtomicU32::new(0);

#[repr(C, packed)]
struct Pointer { limit: u16, base: u64 }

/// # Safety
/// Call once, on the final page tables, with interrupts off.
pub(crate) unsafe fn init() {
    // SAFETY: only this function touches the tables, once. The values follow
    // Intel's manual, volume 3, chapters 2, 3, 6 and 7.
    unsafe {
        let gate = &mut *GATE.0.get();
        gate.kernel_root = space::kernel_root();
        gate.task.rsp0 = (&raw mut gate.context).add(1) as u64;
        gate.task.ist[0] = (&raw mut gate.emergency).add(1) as u64;
        let tss = &raw const gate.task;
        let gdt = &mut gate.segments;
        let base = tss as u64;
        gdt[5] = 103 | (base & 0xFF_FFFF) << 16 | 0x89 << 40 | (base >> 24 & 0xFF) << 56;
        gdt[6] = base >> 32;
        asm!("lgdt [{}]", in(reg) &Pointer { limit: 55, base: gdt.as_ptr() as u64 });
        asm!(
            "push {code}", "lea {t}, [rip + 2f]", "push {t}", "retfq", "2:",
            "mov ss, {data:x}", "mov ds, {none:x}", "mov es, {none:x}", "mov fs, {none:x}", "mov gs, {none:x}",
            "ltr {tss:x}",
            code = const KERNEL_CODE, t = out(reg) _, data = in(reg) 0x10u64, none = in(reg) 0u64, tss = in(reg) 0x28u64,
        );

        let idt = &mut gate.interrupts;
        let mut set = |vector: u64, handler: unsafe extern "C" fn(), user: bool, stack: u64| {
            let at = handler as usize as u64;
            let kind = if user { 0xEE } else { 0x8E };
            idt[vector as usize] = [
                at & 0xFFFF | KERNEL_CODE << 16 | stack << 32 | kind << 40 | (at >> 16 & 0xFFFF) << 48,
                at >> 32,
            ];
        };
        macro_rules! faults { ($($n:literal)*) => { $( set($n, vector::<$n>, false, 0); )* } }
        faults!(0 1 3 4 5 6 7 9 15 16 19 20 22 23 24 25 26 27 28 31);
        macro_rules! faults_with_error { ($($n:literal)*) => { $( set($n, vector_with_error::<$n>, false, 0); )* } }
        faults_with_error!(10 11 12 13 14 17 21 29 30);
        // These can strike anywhere, so they get their own stack.
        set(2, fatal::<2>, false, 1);
        set(8, fatal_with_error::<8>, false, 1);
        set(18, fatal::<18>, false, 1);
        // An interrupt that nobody asked for, such as one that the firmware left. It has to be
        // acknowledged, or it would keep the timer's from ever arriving again.
        (32..256).for_each(|v| set(v, vector::<STRAY>, false, 0));
        set(TIMER, vector::<TIMER>, false, 0);
        set(SPURIOUS, vector::<SPURIOUS>, false, 0);
        set(CALL, vector::<CALL>, true, 0);
        asm!("lidt [{}]", in(reg) &Pointer { limit: 4095, base: idt.as_ptr() as u64 });

        // Every switch is set here, whatever the firmware left. Write-protect applies
        // to the kernel too. x87 and SSE stay off, so no container can see what another
        // left in those registers. What isn't named is off, such as FSGSBASE, with which
        // apps could hide 64 bits for the next one.
        let cr0 = 1u64 << 31 | 1 << 16 | 1 << 5 | 1 << 4 | 1 << 3 | 1 << 2 | 1; // PG, WP, NE, ET, TS, EM, PE
        let mut cr4 = 1u64 << 5 | 1 << 6; // PAE, and machine checks are reported
        let features = if core::arch::x86_64::__cpuid(0).eax >= 7 {
            let f = core::arch::x86_64::__cpuid_count(7, 0);
            (f.ebx, f.ecx)
        } else {
            (0, 0)
        };
        if features.0 & 1 << 7 != 0 { cr4 |= 1 << 20 } // the kernel can't run app memory
        if features.0 & 1 << 20 != 0 { cr4 |= 1 << 21 } // or touch it by accident
        if features.1 & 1 << 2 != 0 { cr4 |= 1 << 11 } // apps can't read where tables are
        asm!("mov cr0, {}", "mov cr4, {}", in(reg) cr0, in(reg) cr4);
        // No breakpoints, and segments start at zero.
        asm!("mov dr7, {}", in(reg) 0u64);
        for register in 0xC000_0100u32..=0xC000_0102 {
            asm!("wrmsr", in("ecx") register, in("eax") 0, in("edx") 0);
        }
        close_other_ways_in();
        start_timer();
    }
}

/// Apps enter the kernel through `CALL` alone. The processor has other ways, which
/// firmware may have left open, and which would run code we didn't choose with the
/// kernel's powers.
fn close_other_ways_in() {
    // SAFETY: every 64-bit CPU has these two registers, and nothing here uses what they
    // switch off. An empty local table can't be used at all.
    unsafe {
        // `syscall`: the lowest bit of EFER.
        asm!("rdmsr", "and eax, -2", "wrmsr", in("ecx") 0xC000_0080u32, out("eax") _, out("edx") _);
        // `sysenter`: a code segment of zero makes it fail.
        asm!("wrmsr", in("ecx") 0x174u32, in("eax") 0, in("edx") 0);
        // Gates in a local descriptor table.
        asm!("lldt {:x}", in(reg) 0);
    }
}

/// Stop now if this computer can't run Cairn, while the firmware's own map still holds.
/// With other tables than the processor expects, it would restart without a word.
pub(crate) fn check() {
    let cr4: u64;
    // SAFETY: only reads.
    unsafe { asm!("mov {}, cr4", out(reg) cr4) };
    assert!(cr4 & 1 << 12 == 0, "five-level page tables aren't supported yet");
}
/// Make entry 4 of the page attributes "write-combining", which nobody uses otherwise. The
/// screen's memory gets it: without, each dot can be a slow trip to the graphics chip.
pub(crate) fn allow_write_combining() {
    // SAFETY: every 64-bit processor has this register, and no page in use has entry 4.
    unsafe { asm!("rdmsr", "and edx, -256", "or edx, 1", "wrmsr", in("ecx") 0x277u32, out("eax") _, out("edx") _, options(nostack)) };
}
/// Newer firmware may keep a second stack that only holds where functions return to. It doesn't
/// outlive the firmware's page tables.
#[inline(always)]
pub(crate) fn leave_shadow_stack() {
    let cr4: u64;
    // SAFETY: only takes back a protection that the firmware's own code had.
    unsafe {
        asm!("mov {}, cr4", out(reg) cr4);
        if cr4 & 1 << 23 != 0 {
            asm!("mov cr4, {}", in(reg) cr4 & !(1 << 23));
        }
    }
}
pub(crate) fn enable_no_execute() {
    assert!(core::arch::x86_64::__cpuid(0x8000_0001).edx & 1 << 20 != 0, "this CPU can't protect memory from execution");
    // SAFETY: the CPU has the feature, so the bit exists.
    unsafe {
        asm!("rdmsr", "or eax, 0x800", "wrmsr", in("ecx") 0xC000_0080u32, out("eax") _, out("edx") _)
    };
}
/// # Safety
/// `root` must map all that the kernel uses.
pub(crate) unsafe fn write_cr3(root: u64) {
    // SAFETY: by our contract.
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack, preserves_flags)) }
}

// ---- Timer -----------------------------------------------------------------

// The interrupt controller, which has the timer, has two modes. The newer one, x2APIC, is the
// only one on some PCs, and its registers can't be reached through memory by mistake.
const APIC_BASE: u32 = 0x1B;
const X2APIC_ON: u32 = 1 << 10;

fn apic_write(register: u64, value: u32) {
    // SAFETY: the timer's registers, mapped as device memory, or numbered from 0x800 up.
    unsafe {
        if X2APIC.load(Relaxed) {
            asm!("wrmsr", in("ecx") 0x800 + (register >> 4) as u32, in("eax") value, in("edx") 0, options(nostack));
        } else {
            ((APIC.load(Relaxed) + register) as *mut u32).write_volatile(value)
        }
    }
}
fn apic_read(register: u64) -> u32 {
    // SAFETY: as above.
    unsafe {
        if X2APIC.load(Relaxed) {
            let value: u32;
            asm!("rdmsr", in("ecx") 0x800 + (register >> 4) as u32, out("eax") value, out("edx") _, options(nostack));
            value
        } else {
            ((APIC.load(Relaxed) + register) as *const u32).read_volatile()
        }
    }
}
/// Some firmware goes on using the older mode behind the scenes, and asks us not to change it.
static KEEP_APIC_MODE: AtomicBool = AtomicBool::new(false);
pub(crate) fn keep_apic_mode() {
    KEEP_APIC_MODE.store(true, Relaxed);
}
/// Use the newer mode if there is one. Only once the firmware is gone, which may not expect it.
fn choose_apic_mode() {
    if X2APIC.load(Relaxed) || KEEP_APIC_MODE.load(Relaxed) || core::arch::x86_64::__cpuid(1).ecx & 1 << 21 == 0 {
        return;
    }
    // SAFETY: the processor has this mode, and can go to it from the older one.
    unsafe { asm!("rdmsr", "or eax, {on:e}", "wrmsr", on = in(reg) X2APIC_ON, in("ecx") APIC_BASE, out("eax") _, out("edx") _) };
    X2APIC.store(true, Relaxed);
}
/// Count how fast the CPU's timer runs, using a delay that the firmware times.
pub(crate) fn measure_timer(wait_10_ms: impl Fn()) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: reads where the interrupt controller is.
    unsafe { asm!("rdmsr", in("ecx") APIC_BASE, out("eax") low, out("edx") high) };
    X2APIC.store(low & X2APIC_ON != 0, Relaxed); // as the firmware left it
    APIC.store((high as u64) << 32 | low as u64 & 0xFFFF_F000, Relaxed);
    apic_write(0xF0, 0x100 | SPURIOUS as u32);
    apic_write(0x3E0, 3); // divide by 16
    apic_write(0x320, 1 << 16); // no interrupt yet
    // The delay may take longer than it says, above all in a virtual machine, but never less.
    // So of several tries, the smallest number is the best, for each clock by itself.
    let (mut count, mut time) = (u32::MAX, u64::MAX);
    for _ in 0..5 {
        apic_write(0x380, u32::MAX);
        let start = cycles();
        wait_10_ms();
        time = time.min(cycles().saturating_sub(start));
        count = count.min(u32::MAX - apic_read(0x390));
    }
    CYCLES_PER_MS.store((time / 10).max(1), Relaxed);
    APIC_COUNT.store(count.max(1), Relaxed);
    APIC.load(Relaxed)
}
fn start_timer() {
    choose_apic_mode();
    apic_write(0xF0, 0x100 | SPURIOUS as u32);
    apic_write(0x350, 1 << 16); // the old interrupt lines stay quiet
    apic_write(0x360, 1 << 16);
    apic_write(0x80, 0);
    apic_write(0x320, 1 << 17 | TIMER as u32); // repeat
    apic_write(0x380, APIC_COUNT.load(Relaxed));
}

// ---- Entry and exit --------------------------------------------------------

// Everything in `.gate` runs, at least in part, on a container's map. It may use nothing
// but `GATE` there.

/// Save the kernel's registers, switch to the container's map and continue the app in
/// `GATE.context`. It "returns" when `trap` below switches back.
#[unsafe(naked)]
#[link_section = ".gate"]
unsafe extern "sysv64" fn enter() {
    naked_asm!(
        "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
        "mov [rip + {gate} + {stack}], rsp",
        "lea rsp, [rip + {gate} + {context}]",
        "mov rax, [rip + {gate} + {root}]",
        "mov cr3, rax",
        "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
        "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
        "add rsp, 16",
        "iretq",
        gate = sym GATE, stack = const offset_of!(Gate, kernel_stack),
        context = const offset_of!(Gate, context), root = const offset_of!(Gate, app_root),
    )
}
#[unsafe(naked)]
#[link_section = ".gate"]
unsafe extern "C" fn vector<const N: u64>() {
    naked_asm!("push 0", "push {n}", "jmp {trap}", n = const N as i32, trap = sym trap)
}
#[unsafe(naked)]
#[link_section = ".gate"]
unsafe extern "C" fn vector_with_error<const N: u64>() {
    naked_asm!("push {n}", "jmp {trap}", n = const N as i32, trap = sym trap)
}
#[unsafe(naked)]
#[link_section = ".gate"]
unsafe extern "C" fn fatal<const N: u64>() {
    naked_asm!("push 0", "push {n}", "jmp {stop}", n = const N as i32, stop = sym stop)
}
#[unsafe(naked)]
#[link_section = ".gate"]
unsafe extern "C" fn fatal_with_error<const N: u64>() {
    naked_asm!("push {n}", "jmp {stop}", n = const N as i32, stop = sym stop)
}
/// From an app: finish filling `GATE.context`, then return from `enter`.
#[unsafe(naked)]
#[link_section = ".gate"]
unsafe extern "C" fn trap() {
    naked_asm!(
        "test byte ptr [rsp + 24], 3",
        "jz {from_kernel}",
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
        "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
        "mov rax, [rip + {gate} + {root}]",
        "mov cr3, rax",
        "mov rsp, [rip + {gate} + {stack}]",
        // The app's flags don't reach the kernel: one of them would switch SMAP off.
        "push 2", "popfq",
        // Nor do these registers reach the next app.
        "xor eax, eax", "mov ds, eax", "mov es, eax", "mov fs, eax", "mov gs, eax",
        "pop r15", "pop r14", "pop r13", "pop r12", "pop rbp", "pop rbx",
        "ret",
        from_kernel = sym from_kernel, gate = sym GATE,
        root = const offset_of!(Gate, kernel_root), stack = const offset_of!(Gate, kernel_stack),
    )
}
/// Something from which there is no way back. It may have struck on either map.
#[unsafe(naked)]
#[link_section = ".gate"]
unsafe extern "C" fn stop() {
    naked_asm!(
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
        "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
        "mov rdi, rsp",
        "mov rax, [rip + {gate} + {root}]",
        "mov cr3, rax",
        "lea rsp, [rip + {emergency} + 16384]",
        "push 2", "popfq",
        "call {handler}",
        "ud2",
        gate = sym GATE, root = const offset_of!(Gate, kernel_root), emergency = sym EMERGENCY, handler = sym kernel_trap,
    )
}
/// From the kernel itself: the timer while idle, or a bug.
#[unsafe(naked)]
unsafe extern "C" fn from_kernel() {
    naked_asm!(
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
        "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
        "cld",
        "mov rdi, rsp",
        "mov rbp, rsp",
        "and rsp, -16",
        "call {handler}",
        "mov rsp, rbp",
        "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
        "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
        "add rsp, 16",
        "iretq",
        handler = sym kernel_trap,
    )
}
extern "sysv64" fn kernel_trap(context: &Context) {
    match context.vector {
        TIMER => on_timer(),
        SPURIOUS => {}
        STRAY => apic_write(0xB0, 0),
        n @ (2 | 18) => panic!("the computer's hardware reported an error (number {n})"),
        n => {
            let at: u64;
            // SAFETY: reads which address faulted. It means something for page faults only.
            unsafe { asm!("mov {}, cr2", out(reg) at) };
            let whose = if context.cs & 3 == 0 { "in the kernel" } else { "while an app ran" };
            panic!("processor fault {n} {whose}, at {:#x} (error {:#x}, last bad address {at:#x})", context.rip, context.error)
        }
    }
}

/// Continue on another stack, for good.
#[unsafe(naked)]
pub(crate) unsafe extern "sysv64" fn switch_stack(top: u64, next: extern "sysv64" fn() -> !) -> ! {
    naked_asm!("mov rsp, rdi", "xor ebp, ebp", "call rsi", "ud2")
}
