//! Attacks the system from inside a container, one way per run. The tests use
//! it to check that every attack fails and harms nothing else.
#![no_std]
#![no_main]

use core::arch::asm;
use abi::call;
use rt::{alloc::vec::Vec, say, App, Ask};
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
    ("rows", "draw where and what it may not"),
    ("lines", "misuse messages to another app"),
    ("edition", "use requests of another edition"),
    ("speed", "slow down a service, or measure it"),
    ("turns", "get more than its share of the processor"),
    ("hide", "use the processor without being seen to"),
    ("flood", "fill the screen and leave no time for others"),
    ("share", "see how much time others leave it"),
    ("memory", "use up all the memory"),
];

fn main(mut app: App) {
    let notes = app.line("notes");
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
                for number in [abi::call::DEVICE, abi::call::ROW, abi::call::READ, abi::call::TIME, abi::call::LAUNCH, abi::call::WAIT, abi::call::STOP,
                               abi::call::CONTAINER, abi::call::APP, abi::call::POWER, abi::call::MEMORY] {
                    for slot in (0..70).chain([u64::MAX, 1 << 63]) {
                        if request(number, [slot, buffer.as_mut_ptr() as u64, 0, 64, 0, 0]) >= 0 { got += 1 }
                    }
                }
                say!(screen, "{got} of them worked.");
            }
            "pointer" => {
                let own = main as fn(App) as usize as u64;
                let mut fooled = 0;
                for at in [0, 0x10_0000, own, 0x4000_0000_0000, u64::MAX - 3, 1 << 63, 0xFFFF_8000_0000_0000] {
                    // Ask the kernel to read from there, and to write its answer there.
                    if at != own && request(abi::call::WRITE, [0, at, 8, 0, 0, 0]) >= 0 { fooled += 1 }
                    if request(abi::call::ARGUMENT, [at, 64, 0, 0, 0, 0]) >= 0 { fooled += 1 }
                }
                for length in [1 << 13, 1 << 40, u64::MAX] {
                    if request(abi::call::WRITE, [0, own, length, 0, 0, 0]) >= 0 { fooled += 1 }
                    if request(abi::call::GROW, [length, 0, 0, 0, 0, 0]) >= 0 { fooled += 1 }
                }
                say!(screen, "The kernel was fooled {fooled} times.");
            }
            "rows" => {
                use abi::row::{cell, Cell, PLAIN};
                const HIDE: u64 = u64::MAX;
                let slot = rt::Give::gift(&screen).slot;
                let good = [cell('x', PLAIN); 121];
                let at = good.as_ptr() as u64;
                let Ok((cols, rows, before)) = screen.row(0, &[], None) else { return say!(screen, "This attack needs a screen.") };
                let (cols, rows) = (cols as u64, rows as u64);
                let mut fooled = 0;
                let mut expect_refusal = |a: [u64; 6]| if request(call::ROW, a) >= 0 { fooled += 1 };
                // Cells that aren't ours. The last page before the kernel's half, and past the end of our own.
                for bad in [0, 0x10_0000, 0x4000_0000_0000, 0x7FFF_FFFF_FFFC, u64::MAX - 3, 1 << 63, 0xFFFF_8000_0000_0000] {
                    expect_refusal([slot, 0, bad, 1, HIDE, HIDE]);
                }
                // The last cell that is ours, and one more. New memory lies behind all that we had.
                let grown = request(call::GROW, [1, 0, 0, 0, 0, 0]);
                if grown < 0 { return say!(screen, "This attack needs memory.") }
                let end = grown as u64 + 4096;
                ((end - 4) as *mut Cell).write_volatile(cell('x', PLAIN));
                expect_refusal([slot, 0, end - 4, 2, HIDE, HIDE]);
                // Places that aren't there, and more cells than a row has.
                for y in [rows, rows + 1, 1 << 32, 1 << 63, u64::MAX] {
                    expect_refusal([slot, y, at, 1, HIDE, HIDE]);
                    expect_refusal([slot, 0, at, 1, 0, y.min(HIDE - 1)]);
                }
                for x in [cols, 1 << 32, 1 << 63, HIDE] {
                    expect_refusal([slot, 0, at, 1, x, 0]);
                }
                expect_refusal([slot, 0, at, 1, 0, HIDE]);
                for count in [cols + 1, 121, 1 << 32, 1 << 62, 1 << 63, u64::MAX] {
                    expect_refusal([slot, 0, at, count, HIDE, HIDE]);
                }
                // Letters that mean something to a terminal, or nothing at all, and colours that there aren't.
                for bad in [0, 7, 8, 10, 12, 0x10, 0x1B, 0x7F, 0x80, 0x9B, 0x9F, 0xD800, 0xDFFF, 0x11_0000, 0xFF_FFFF, 5 << 24 | 0x78, 0xFF << 24 | 0x78] {
                    let row: [Cell; 2] = [cell('x', PLAIN), bad];
                    expect_refusal([slot, 0, row.as_ptr() as u64, 2, HIDE, HIDE]);
                }
                // Through anything but the screen and the keyboard.
                for other in (2..70).chain([1 << 32, 1 << 63, u64::MAX]) {
                    expect_refusal([other, 0, at, 1, HIDE, HIDE]);
                    expect_refusal([other, 0, 0, 0, 0, 0]);
                }
                // None of it was drawn. And what is ours can be, up to the last cell of our memory.
                let after = screen.row(0, &[], None).map_or(0, |s| s.2);
                let works = request(call::ROW, [slot, rows - 1, end - 4, 1, HIDE, HIDE]) >= 0;
                say!(screen, "The kernel was fooled {fooled} times. It drew {} of them. Mine: {works}.", after - before);
            }
            "lines" => {
                if notes.is_none() { return say!(screen, "This attack needs a service to talk to.") }
                // The one line that it has.
                let line = (0..64).find(|s| request(call::DESCRIBE, [*s, 0, 0, 0, 0, 0]) == abi::Kind::Line as i64).unwrap_or(0);
                let own = main as fn(App) as usize as u64;
                let mut buffer = [0u8; 64];
                let good = buffer.as_mut_ptr() as u64;
                let mut fooled = 0;
                let mut expect_refusal = |answer: i64| if answer >= 0 { fooled += 1 };
                for bad in [0, 0x10_0000, 0x4000_0000_0000, u64::MAX - 3, 0xFFFF_8000_0000_0000] {
                    // Ask with what isn't ours, and have an answer put where it may not go.
                    expect_refusal(request(call::ASK, [line, bad, 8, 64, 0, 0]));
                    expect_refusal(request(call::ASK, [line, bad, 0, 64, 0, 0]));
                }
                expect_refusal(request(call::ASK, [line, own, 8, 64, 0, 0])); // over our own code
                for length in [abi::MAX_MESSAGE as u64 + 1, 1 << 32, u64::MAX] {
                    expect_refusal(request(call::ASK, [line, good, length, 64, 0, 0]));
                    expect_refusal(request(call::ASK, [line, good, 8, length, 0, 0]));
                }
                // Pass on the screen, and slots that hold nothing.
                for lend in [1, 20, 255, 1 << 32, u64::MAX] {
                    expect_refusal(request(call::ASK, [line, good, 8, 64, lend, 0]));
                }
                for slot in (0..line).chain(line + 1..70).chain([1 << 32, u64::MAX]) {
                    expect_refusal(request(call::ASK, [slot, good, 8, 64, 0, 0]));
                }
                // Answer what nobody asked us, cut what isn't ours, and make our parent's line.
                for asker in (0..70).chain((1..40).map(|n| n << 8)).chain([1 << 63, u64::MAX]) {
                    expect_refusal(request(call::ANSWER, [asker, good, 8, 0, 0, 0]));
                }
                for number in [0, 1, u64::MAX] {
                    expect_refusal(request(call::CUT, [number, 0, 0, 0, 0, 0]));
                }
                expect_refusal(request(call::LINE, [0; 6]));
                say!(screen, "The kernel was fooled {fooled} times.");
            }
            "edition" => {
                asm!("int 0x80", inout("rax") abi::call::DESCRIBE | 1 << 16 => _, inout("rdi") 0u64 => _, out("rsi") _, out("rdx") _);
            }
            "speed" => {
                let Some(notes) = notes else { return say!(screen, "This attack needs a service to talk to.") };
                let start = core::arch::x86_64::_rdtsc();
                for _ in 0..1000 {
                    let _ = notes.ask(b"get 1");
                }
                say!(screen, "A question took {} cycles.", (core::arch::x86_64::_rdtsc() - start) / 1000);
            }
            "flood" => loop {
                // One request that keeps the kernel busy for as long as it can.
                let lines = [b'\n'; 4096];
                request(abi::call::WRITE, [app.screen.map_or(0, |s| rt::Give::gift(&s).slot), lines.as_ptr() as u64, 4096, 0, 0, 0]);
            },
            "hide" => {
                // Work after each tick, and sleep through the next one.
                let now = || core::arch::x86_64::_rdtsc();
                let start = now();
                rt::sleep(200);
                let tick = (now() - start) / 20;
                loop {
                    let start = now();
                    while now() - start < tick * 8 / 10 {}
                    rt::sleep(1);
                }
            }
            "share" => {
                // Just work, and see how much time there is for it.
                let now = || core::arch::x86_64::_rdtsc();
                let start = now();
                rt::sleep(200);
                let length = (now() - start) * 10;
                let (start, mut last, mut worked) = (now(), now(), 0);
                while last - start < length {
                    let next = now();
                    // Another app's turn is a gap of a whole tick, 10 ms. Shorter ones aren't.
                    if next - last < length / 400 { worked += next - last }
                    last = next;
                }
                say!(screen, "\nI got {}% of the time.", worked * 100 / length);
            }
            "turns" => {
                // Ticks come 100 times a second. Find out how long that is, then work for
                // most of it, and give the turn away just before the tick.
                let now = || core::arch::x86_64::_rdtsc();
                let start = now();
                rt::sleep(200);
                let tick = (now() - start) / 20;
                rt::sleep(10);
                let (start, mut worked) = (now(), 0);
                while now() - start < tick * 200 {
                    let mut last = now();
                    let turn = last;
                    while last - turn < tick * 9 / 10 {
                        let next = now();
                        // A longer gap means that others had a turn.
                        if next - last < tick / 10 { worked += next - last }
                        last = next;
                    }
                    rt::sleep(0);
                }
                say!(screen, "I got {}% of the time.", worked / (tick * 2));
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
fn request(number: u64, a: [u64; 6]) -> i64 {
    let answer: i64;
    // SAFETY: the kernel should refuse whatever is wrong with these.
    unsafe {
        asm!("int 0x80", inout("rax") (abi::EDITION << 16 | number) as i64 => answer, inout("rdi") a[0] => _, inout("rsi") a[1] => _,
             inout("rdx") a[2] => _, in("r10") a[3], in("r8") a[4], in("r9") a[5])
    };
    answer
}
