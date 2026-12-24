//! Attacks the system from inside a container, one way per run. The tests use
//! it to check that every attack fails and harms nothing else.
#![no_std]
#![no_main]

use core::arch::asm;
use rt::{alloc::vec::Vec, say, App, Lend};
rt::app!(main);

pub const ATTACKS: &[(&str, &str)] = &[
    ("read", "read the kernel's memory"),
    ("write", "overwrite the kernel's memory"),
    ("code", "change its own code"),
    ("data", "run data as if it were code"),
    ("stack", "run past the end of its stack"),
    ("null", "use a null pointer"),
    ("port", "talk to hardware directly"),
    ("halt", "switch off interrupts"),
    ("sse", "look in registers other apps may have used"),
    ("leftovers", "find what another app left in the processor"),
    ("syscall", "enter the kernel by a way it doesn't use"),
    ("sysenter", "enter the kernel by an older way"),
    ("slots", "use permissions it wasn't given"),
    ("pointer", "trick the kernel into writing for it"),
    ("channel", "misuse messages to another app"),
    ("memory", "use up all the memory"),
];

fn main(app: App) {
    let Some(screen) = app.screen else { return };
    let Some((name, about)) = ATTACKS.iter().find(|a| a.0 == app.argument) else {
        say!(screen, "Choose an attack, such as: breakout read\n");
        for (name, about) in ATTACKS {
            say!(screen, "  {name:<9} {about}");
        }
        return;
    };
    say!(screen, "Trying to {about}...");
    // SAFETY: none. Each of these breaks the rules on purpose.
    unsafe {
        match *name {
            "read" => { core::hint::black_box((0x10_0000 as *const u64).read_volatile()); }
            "write" => (0x10_0000 as *mut u64).write_volatile(1),
            "code" => (main as fn(App) as usize as *mut u8).write_volatile(0xC3),
            "data" => {
                let code = [0xC3u8; 16];
                asm!("call {}", in(reg) code.as_ptr(), clobber_abi("C"));
            }
            "stack" => { dive(0); }
            "null" => { core::hint::black_box((8 as *const u64).read_volatile()); }
            "port" => asm!("out dx, al", in("dx") 0x64u16, in("al") 0xFEu8),
            "halt" => asm!("cli"),
            "sse" => asm!("movaps xmm0, xmm1"),
            "leftovers" => {
                let mut found = [0u16; 4];
                asm!("mov {0:x}, ds", "mov {1:x}, es", "mov {2:x}, fs", "mov {3:x}, gs",
                     out(reg) found[0], out(reg) found[1], out(reg) found[2], out(reg) found[3]);
                say!(screen, "I found {found:?}.");
                // For the next app: a segment that we may load, though it does nothing.
                asm!("mov ds, {0:x}", "mov es, {0:x}", "mov fs, {0:x}", "mov gs, {0:x}", in(reg) 27);
            }
            "syscall" => asm!("syscall", out("rcx") _, out("r11") _),
            "sysenter" => asm!("sysenter"),
            "slots" => {
                // Every request, on every slot, as if it held whatever is needed.
                let mut got = 0;
                let mut buffer = [0u8; 64];
                for number in [abi::call::READ, abi::call::TIME, abi::call::LAUNCH, abi::call::WAIT, abi::call::STOP,
                               abi::call::CONTAINER, abi::call::APP, abi::call::POWER, abi::call::MEMORY] {
                    for slot in (0..70).chain([u64::MAX, 1 << 63]) {
                        if request(number, slot, buffer.as_mut_ptr() as u64, 0, 64) >= 0 { got += 1 }
                    }
                }
                say!(screen, "{got} of them worked.");
            }
            "pointer" => {
                let own = main as fn(App) as usize as u64;
                let mut fooled = 0;
                for at in [0, 0x10_0000, own, 0x4000_0000_0000, u64::MAX - 3, 1 << 63, 0xFFFF_8000_0000_0000] {
                    // Ask the kernel to read from there, and to write its answer there.
                    if at != own && request(abi::call::WRITE, 0, at, 8, 0) >= 0 { fooled += 1 }
                    if request(abi::call::ARGUMENT, at, 64, 0, 0) >= 0 { fooled += 1 }
                }
                for length in [1 << 13, 1 << 40, u64::MAX] {
                    if request(abi::call::WRITE, 0, own, length, 0) >= 0 { fooled += 1 }
                    if request(abi::call::GROW, length, 0, 0, 0) >= 0 { fooled += 1 }
                }
                say!(screen, "The kernel was fooled {fooled} times.");
            }
            "channel" => {
                let Some(line) = app.channels.first() else { return say!(screen, "This attack needs a service to talk to.") };
                let line = line.slot().trailing_zeros() as u64;
                let own = main as fn(App) as usize as u64;
                let mut fooled = 0;
                let mut expect_refusal = |answer: i64| if answer >= 0 { fooled += 1 };
                for bad in [0, 0x10_0000, 0x4000_0000_0000, u64::MAX - 3, 0xFFFF_8000_0000_0000] {
                    // Send what isn't ours, and have an answer put where it may not go.
                    expect_refusal(request(abi::call::SEND, line, bad, 8, 0));
                    expect_refusal(request(abi::call::CALL, line, bad, 0, 64));
                }
                expect_refusal(request(abi::call::CALL, line, own, 8, 64)); // over our own code
                for length in [4161, 1 << 32, u64::MAX] {
                    expect_refusal(request(abi::call::SEND, line, own, length, 0));
                    expect_refusal(request(abi::call::CALL, line, own, 8, length));
                }
                // Pass on the screen, and slots that hold nothing.
                for lend in [1, 20, 255] {
                    expect_refusal(request(abi::call::SEND, line, own, 8, lend));
                }
                for slot in (0..line).chain(line + 1..70).chain([1 << 32, u64::MAX]) {
                    expect_refusal(request(abi::call::SEND, slot, own, 8, 0));
                    expect_refusal(request(abi::call::CALL, slot, own, 8, 64));
                }
                for slots in [0, 1, 1 << 40, u64::MAX] {
                    expect_refusal(request(abi::call::RECEIVE, slots, own, 64, 0));
                }
                say!(screen, "The kernel was fooled {fooled} times.");
            }
            _ => {
                let mut hoard: Vec<Vec<u8>> = Vec::new();
                loop {
                    hoard.push(rt::alloc::vec![1u8; 100_000]);
                }
            }
        }
    }
    say!(screen, "Still here.");
}

#[inline(never)]
#[allow(unconditional_recursion)]
fn dive(n: u64) -> u64 {
    let big = core::hint::black_box([n; 100]);
    dive(n + 1) + big[(n % 100) as usize]
}
fn request(number: u64, a: u64, b: u64, c: u64, d: u64) -> i64 {
    let answer: i64;
    // SAFETY: the kernel should refuse whatever is wrong with these.
    unsafe { asm!("int 0x80", inout("rax") number as i64 => answer, in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d) };
    answer
}
