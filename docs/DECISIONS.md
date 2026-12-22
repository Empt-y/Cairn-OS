# Decisions

Newest last. Add to this list; don't rewrite it.

| Date | Decision | Why |
|---|---|---|
| 2026-12-22 | New 64-bit kernel; RDOS stays a prototype | RDOS is 32-bit with no memory protection |
| 2026-12-22 | Rust now, our own language later | The OS will show what the language needs. Rattle can't run without Linux yet |
| 2026-12-22 | UEFI only, no BIOS boot | It is what current PCs have, and it needs no boot assembly |
| 2026-12-22 | The kernel is itself the UEFI program | One file, no separate loader to keep in step |
| 2026-12-22 | Single-processor kernel loop, interrupts off | No locks or data races. Revisit for several processors |
| 2026-12-22 | Slots, not users and permissions | What an app wasn't given, it can't name |
| 2026-12-22 | x87 and SSE off for apps | They could carry data between containers. Turn on once they are saved and cleared |
| 2026-12-22 | Timer polling for keyboard and serial | Simple and enough for typing. Disks will need interrupts |
| 2026-12-22 | Owner: cryptography may use third-party crates | Home-made cryptography can pass its tests and still leak keys |
| 2026-12-22 | Owner: hybrid key exchange is allowed, so X-Wing stays | An attacker has to break both halves. LCHFS already uses it |
| 2026-12-22 | Owner: add a tiny hypervisor that guards the kernel, as stage 4 | A kernel bug could otherwise switch off memory protection. After the disk work, because it goes underneath without changing apps |
| 2026-12-22 | Messages are copied directly between two waiting containers | No kernel memory to fill or account for. Costs a sender some waiting |
| 2026-12-22 | Only channels can travel in messages | Otherwise an app could end up with more than you agreed to |
| 2026-12-22 | `breakout` lists the notes service | It needs a service to attack |
| 2026-12-22 | Owner: use Rattle wherever possible | See "Rattle" in DESIGN.md for what that means before it can run here |
| 2026-12-22 | No IOMMU, no disk | A driver that could reach all memory would make containers meaningless. Revisit if real PCs turn out to need it |
| 2026-12-22 | The disk driver can't write | Reading LCHFS comes first, and a bug can't harm a drive that is never written |
| 2026-12-22 | Drivers poll instead of taking interrupts | Every device interrupt stays blocked, which is simpler and safer. Costs some processor time |
| 2026-12-22 | Owner: remove C and C++ entirely, tools included | See NO_C.md. It also rules out crates that wrap C libraries, cryptography included |

## Third-party crates

None yet. Cryptography is allowed; list each crate here with its version and purpose.
