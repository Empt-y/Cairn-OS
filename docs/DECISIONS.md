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
| 2026-12-22 | Our own zstd decoder, without dictionaries or streaming | LCHFS needs neither |
| 2026-12-22 | The zstd decoder is stricter than the reference | Damaged data should be noticed early. Ours always checks where Huffman streams end, that copies stay within the window, and that a compressed block isn't empty. The reference skips each of these at times |
| 2026-12-22 | The zstd decoder accepts an FSE table with a single symbol | RFC 8878 rules it out in one place and allows it in another, the reference accepts it, and what it means is clear |
| 2026-12-22 | The kernel switches off `syscall`, `sysenter` and the local descriptor table at start | Firmware may leave them on, and then any app could enter the kernel at an address that nobody chose. The tests start one computer with `syscall` already on |
| 2026-12-22 | Owner: Cairn is open source, under Apache 2.0. LCHFS isn't | LCHFS's code and notes on how it works inside stay out of this repository. How the two fit together is still to be decided |
| 2026-12-22 | Owner: later, a container for Linux apps, and a detachable one for local AI | Existing software can run without weakening the rest, and AI models can run on your own machine |
| 2026-12-24 | Lines with numbers replace channels | An app could take another's answer, and a service had room for 31 clients. See KERNEL_REVIEW.md |
| 2026-12-24 | Messages get a crate of their own, from which Rust and Rattle compile the same source | A twin can differ from what runs. This can't |
| 2026-12-24 | A question hands over the turn, and the answer hands it back to its giver only | Asking a service beside a busy app took 20 ms. Handing it to whoever is answered let a client take the turns of others |
| 2026-12-24 | Turns go round by family, and a family has at most 16 containers | Otherwise an app that starts many gets nearly all the time, or every place |
| 2026-12-24 | Showing text stops after 1 ms, not after a number of characters | How long a character takes differs a thousandfold between machines |
| 2026-12-24 | Page tables are the only record of an app's memory, and all of it counts | A driver could make the kernel keep more and more, until the computer stopped |
| 2026-12-24 | Apps' maps have only the way into the kernel | The processor's marks alone don't stop attacks such as Meltdown |
| 2026-12-24 | At most 4 MB for each app, until files need more | It keeps mistakes small. The app list says how much each may have |
| 2026-12-24 | The prebuilt Rattle compiler is used for proofs | Its files are the same as those that others built from source. Building it takes hours and 32 GB |
| 2026-12-24 | No zstd compressor before Cairn can write files | A disk can hold data that isn't compressed |
| 2026-12-24 | x2APIC where there is one, unless the firmware asks us not to | Some firmware has it on already, and it can't always be switched off. It also needs no memory mapping |
| 2026-12-24 | When the kernel stops, the screen says why in plain words | Most PCs have no serial port, so there was nothing to go by |
| 2026-12-24 | Every screen that the firmware set up shows the same | With two graphics chips, we can't tell which one leads to the panel |
| 2026-12-24 | Interrupts that nobody asked for are acknowledged and forgotten | One that the firmware left could otherwise stop the clock for good |
| 2026-12-24 | Hyper-V is a second place to test, but gets no drivers of its own | They would help in no real PC |
| 2026-12-24 | Naming a file when you start an app is the permission to open it | A question that comes every time gets a yes without reading |
| 2026-12-24 | What an app takes of your files is separate from the services it uses | Nobody can ask for a line to all files, whatever a listing says |
| 2026-12-24 | Rights to read, list and open, checked in one open crate | The closed file service then decides nothing about who may do what |
| 2026-12-24 | What an app was handed is taken back when it ends | It could pass a line to a service, and use it there for good |
| 2026-12-24 | Lines to other services are taken back in the same way | A line to the disk service, passed on by an app that had ended, could still read the whole disk |
| 2026-12-24 | Waiting for a service to take something back has a limit | A slow drive would otherwise keep you from the prompt. It is asked again before the next command |
| 2026-12-24 | A question from whoever started a container comes before all others | Behind busy apps, the shell could neither get at your files nor take anything back |
| 2026-12-24 | Links are shown and not followed | A link in a folder that you hand over could lead out of it |
| 2026-12-24 | The owners and modes that Linux keeps with files are ignored | Cairn has no users. A line is what counts |
| 2026-12-24 | "Use your disk" is now "read everything on your disk", and asked every time | Whoever can read blocks can read every file |
| 2026-12-24 | The disk service ends when its drive doesn't answer, after saying why | A late answer could end up in a later question. The next one starts the drive afresh |
| 2026-12-24 | The file service ends itself when the disk service or the drive is gone | Going on would make a sound disk look damaged |
| 2026-12-24 | 16 MB for `library` | Its lists of all files and records have to fit |
| 2026-12-24 | Permissions for files moved out of the closed service, into `desk` | Nobody outside can check the closed one. Now it never learns who asks |
| 2026-12-24 | Those rules are a crate of their own, `permits` | Small and plain enough for Rattle to prove from the same source |
| 2026-12-24 | `permits` also gives lines and accounts their numbers | Then it is proved too that none comes twice, which rested on `desk` before |
| 2026-12-24 | `desk` refuses a part of a list whose names aren't in order, behind the last one | A reader that is wrong or hostile could keep a list going for ever |
| 2026-12-24 | Stopping `desk` stops the reader as well, and the shell says so when files stay stuck | Whoever stops it wants to start afresh, and only `desk` uses the reader |
| 2026-12-24 | Searching a damaged disk goes in small steps, and the asker asks again | One prepared file made everybody wait for most of a second |
| 2026-12-24 | 96 MB for `library`, instead of 16 | With 16 it refused a disk with 13 GB in use. It takes only what the disk needs |
| 2026-12-24 | The IOMMU stays off unless there is a drive for Cairn | Cutting off the graphics chip or the firmware's USB on a real PC could leave a black screen, and there is no driver to confine |
| 2026-12-24 | Without the IOMMU, memory that the firmware used stays unused if there are 512 MB of other | Some firmware leaves devices running that still write there |
| 2026-12-24 | The start leaves a mark on the screen at each step | Until the kernel can speak, a failed start looked the same wherever it failed |
| 2026-12-24 | The clock's interrupt has the highest number | One left over from the firmware could come again and again, and always before it |
| 2026-12-25 | The disk driver can write now, but only through a line that was made for it | Files are to be saved. An app that may read the whole disk still can't change it |
| 2026-12-25 | A drive that doesn't confirm its reset isn't used | An old request to write could land on top of newer data |
| 2026-12-25 | The file service uses LCHFS's new engine | It opens a full disk at once instead of going through all of it, needs less memory, and is the one that will write. Older disks can't be read any more; nobody has any |
| 2026-12-25 | A list goes on behind a place, a number, instead of behind a name | The new engine has no order of names. Apps that show a list sort it. `desk` only has to see that the number rises |
| 2026-12-25 | A list says if part of the folder can't be read | Something would be missing without a word otherwise, and the shell would say that a file doesn't exist |
| 2026-12-25 | `desk` refuses a part of a list that is empty but not the last, too long, or has impossible names | The reader isn't ours to check. It could make an app wait without a word, or run out of memory |
| 2026-12-25 | An answer ends after a certain amount of reading, also if it only found damage | One damaged or prepared folder made all others wait for seconds |
| 2026-12-25 | If part of a folder can't be read, the shell asks before it takes a name that others may look like | The numbers of names that look the same can change then, and another file would be opened without a word |
| 2026-12-25 | The file service still gets a line that can only read | Rights to write files come first, with their proof |
| 2026-12-25 | Owner: a finished Cairn has no unsafe code and no C or C++, without exceptions | Until that is true, releases are called previews. Unsafe code in the few crates of rule 2 is a debt and not a permanent exception |
| 2026-12-25 | Owner: each app in a container of its own, Linux and Windows apps too. No two apps share a guest | Their private data would mix, and it would be harder to say what each may do |
| 2026-12-25 | Owner's long-term goal: apps handed out as containers bring proofs that Cairn checks itself | People can see what an app is sure to do, without trusting its author. A trial with one small app comes first |
| 2026-12-25 | Owner: LCHFS becomes open source under Apache 2.0, once its new engine is finished and tested | It was the only part of Cairn that nobody else could check, and the one trusted with people's files |
| 2026-12-25 | Each device gets the lowest free number at the IOMMU, instead of one made from its place on its bus | Two drives on different buses had the same number, and the unit may then use what it remembers of one for the other. Only one drive is handed out so far, so it never happened |
| 2026-12-25 | If part of a folder can't be read, a name in quotes gets a question too: the one with quotes in its name may be in that part | What was shown with quotes is meant first, so another file could have been opened instead without a word |
| 2026-12-25 | `snoop` also runs with less than a folder: only names, only one file, or only size and date | Nothing noticed when the shell gave an app all rights instead of these |
| 2026-12-26 | Apps draw whole rows of letters with a request of their own, ROW, and get no way to send commands to the screen | A letter can't mean something else there, and each request is checked in full before anything changes |
| 2026-12-26 | Every answer to ROW has a count of what was shown so far | An editor can tell that somebody drew over its text, and doesn't use a key that was pressed without seeing it |
| 2026-12-26 | An app ends in one step with all that it started: first their lines and waits, then their memory | One after another, a line could still be handed to an app that was about to go |
| 2026-12-26 | Lines can be bound to one container, by a number that no other container ever gets | A place is used again after an app has ended. A line for the old app must not become one for the new one |
| 2026-12-26 | A question comes back if its asker gives up the line it asked through or the one it lends | It would otherwise be taken with something else in that slot, or through a line that is gone |
| 2026-12-26 | The proofs also say who ends with an app, what the others lose, and that they are told | Planted mistakes in the code showed that the older claims allowed all of this to go wrong |
| 2026-12-26 | The letters are a crate that the kernel and apps share | An app can tell whether a letter will be there, so `show` says when something is missing and `edit` protects it |
| 2026-12-26 | File names keep a `?` for every letter beyond ASCII | Nobody can type those yet, and 51 groups of letters look exactly the same, such as the Latin and the Cyrillic a. A name must not pass for another |
| 2026-12-26 | The rules for saving are a crate without devices, shared by the two services that need them | They can be tried in every order, and proved, before anything is written to a disk |
| 2027-01-01 | Naming a file for an app whose listing says `change` lets it read and change that one file, without a question | It is the same rule as for reading. `apps` says it in words, and `edit` changes nothing before Ctrl+S |
| 2027-01-01 | The right to change a file is kept by `desk`, beside `permits` and not in it | `permits` is proved, and the proof couldn't be run again where this was written. It should move there before files on a disk are changed |
| 2027-01-01 | That right is for one file, goes with the right to read it, and never comes from a folder | Saving compares with the version that was read, and nothing needs more so far |
| 2027-01-01 | For `finish`, the owner of a save is the account of whoever saves, and the grant is the number of the line | The kernel says through which line a question came, and neither number comes twice |
| 2027-01-01 | The new text waits at whoever has the files, not in `desk` | `desk` stays small, and storage has to hold all of it before it accepts |
| 2027-01-01 | When `desk` ends, the shell ends the reader too. It numbers the services that it starts, and `desk` takes its birth from that | `finish` asks for both: a new desk must not go on with an old storage, and births have to rise |
| 2027-01-01 | `desk` keeps no reports for later | An answer reaches the editor unless that has ended, and then nobody is left to ask |
| 2027-01-01 | `samples` may have 16 MB, instead of 4 | It keeps what was saved, and a new text beside the old one |
| 2027-01-01 | `edit` without a name still opens the practice text | You can try the keys without touching a file |
| 2027-01-01 | GitHub runs the build, `tests/run.py` and `tests/no_c.py` on every push, on Ubuntu 26.04 with KVM | A mistake shows before it is merged. The QEMU 8.2 of Ubuntu 24.04 can't imitate x2APIC, and two checks failed with it |
| 2027-01-01 | The tests crash a service from outside, by spoiling its code through QEMU's debugger | No app can crash `notebook`, and a way to do so shouldn't be built into Cairn only for a test |
| 2027-01-01 | A driver gets memory that it shares with a device back only with the answer, and what is in it only as one copy | The old interface copied too, but a driver could read before the answer, or check one copy and use another. Types cost nothing while it runs, and need no new unsafe code |
| 2027-01-01 | Owner: LCHFS is to be open, so the documents stop calling it closed | It was agreed on 2026-12-25. Its repository is still private and its licence still reserves all rights, so its code stays out of this one until the owner changes both |
| 2027-01-01 | Files on a disk can be saved before the right to change them is in `permits` | This replaces the row above that wanted it the other way round. `desk` checks that right and it is tested. The proof is the next step |
| 2027-01-01 | Only whoever has the files gets a line to the disk that can write | It is one more thing to trust with the disk. `drive` still gets one that can only read |
| 2027-01-01 | Saving has two steps: the new text is made ready beside the old one, and then it takes its place | Everything that can fail harmlessly, such as a full disk, comes first and can be told as "not saved". Only the second step can leave a doubt |
| 2027-01-01 | The barrier of `finish` comes before the first save, not when the service starts | Until somebody saves, nothing at all is written. So looking at a disk never changes it |
| 2027-01-01 | The shell keeps how the saves stood when a service ended, and gives it to the next. If that is in doubt, nothing is saved until Cairn restarts | The shell outlives the services. Nobody else could say what a drive may still do |
| 2027-01-01 | Nothing is written to a disk that is damaged or that had errors when it was opened | What is left on it shouldn't be put at risk. It can still be read |
| 2027-01-01 | `edit` refuses to open a file that couldn't be saved | Otherwise people find out after they have typed |
| 2027-01-01 | `library` gets the clock | A file that was saved has to have the date of that. It is taken as Greenwich time |
| 2027-01-01 | Owner: LCHFS is under the AGPL 3.0, and not Apache 2.0 as decided on 2026-12-25. Cairn stays under Apache 2.0 | Whoever changes LCHFS and passes it on, or offers it over a network, has to share the source. The owner asked about a ban on commercial use, but then it wouldn't be open source |
| 2027-01-01 | A build that includes LCHFS is passed on under the AGPL as a whole. Nothing of LCHFS goes into this repository | Apache 2.0 code may go into an AGPL work, but not the other way round. So Cairn by itself stays free of the AGPL's terms |
| 2027-01-01 | The NVMe driver comes before the first start on a real PC, and is tested with QEMU's drive | Owner asked for it. Their PC isn't free for some days, and most of the driver can be shown without it |
| 2027-01-01 | The kernel hands out only drives on a list of makers and models, and it has only QEMU's two | `docs/REAL_PC.md` promises that a PC's own drives are safe. A driver that is read-only could still be replaced by one that isn't, so a promise by the driver would be weaker. The owner decides when real drives are added |
| 2027-01-01 | `virtio` became `disks`, with one file for each kind of drive | Checks, waiting and the rule that memory comes back only with an answer are the same for both, and are written once |
| 2027-01-01 | The NVMe driver has one request under way at a time, and no interrupts | The disk service answers one question at a time anyway. It can become faster later |
| 2027-01-01 | An NVMe answer is known by the number of its request, and not by the bit that NVMe has for that | The number comes in the same 4 bytes. The place is filled with another number before, so an old answer can't pass for a new one, and `rt` needs nothing new |
| 2027-01-01 | When a driver ends, the kernel also resets its device, if that can be reset | In QEMU, a slow NVMe drive answered after its driver had ended, into memory that the kernel had by then, and Cairn stopped. The reset takes up to 100 ms, which the next driver waits for, and not whoever runs meanwhile |
| 2027-01-01 | A new file is a save over the version `NOTHING`, and a line to one name in one folder | `finish` and `permits` stay as they are, with their proofs. For `permits` such a line is one to the folder without any rights, and `desk` keeps the rest |
| 2027-01-01 | A new file comes with all of its contents in one step | After a power cut it is there whole, or not at all. An empty file with the right name would look like lost work |
| 2027-01-01 | The right to make files is one of its own, for one folder. `edit` gets it for the folder of the file that you name, since its listing has `beside` | It has to save under a name that you type in it, and no app can prove who typed something. This right can do little harm: nothing is seen, changed or replaced. It can fill the disk, and try out which names are taken |
| 2027-01-01 | A name that nothing has opens a new file without a question, unless there is one that is nearly the same | Nothing is made before Ctrl+S, and `edit` says that the file is new. With a similar name it is often a typing mistake |
| 2027-01-01 | `edit` saves under another name only in the same folder | It has no right to any other. To get a file into another folder, name it there when you start `edit` |
| 2027-01-01 | New names have only ASCII, and none of `? / \ "` | Others are shown with a `?` or can't be typed, so you couldn't be sure which file it is |
| 2027-01-02 | The IOMMU is on whether there is a drive for Cairn or not. This replaces the decision of 2026-12-24 | What spoke against it was the picture going dark. Now the firmware's devices keep the memory that it says they need. If a firmware forgets some, VT-d can be switched off in its settings |
| 2027-01-02 | Memory that a device still needs is set apart before anything else is handed out, and a device that has some goes to no driver | The firmware may use both at any time. A driver would get in its way, or see what isn't its own |
| 2027-01-02 | A device gets nothing if the firmware says that it needs the memory that Cairn lies in | The firmware is wrong then, and the device could change the kernel |
| 2027-01-02 | If one IOMMU can't be switched on, the others are, and `status` says that only some devices are held back | It is better than none. A drive is still used only under one that works |
| 2027-01-02 | The second IOMMU in the tests is a stand-in, a piece of shared memory with a thread behind it | QEMU has only one. What Cairn writes for it can be checked in full, though it stops no device |
| 2027-01-02 | The rights to change a file and to make files are in `permits`, with proof. `desk` keeps only the names of new files | This replaces the rows of 2027-01-01 that kept them in `desk`. What apps may do stays the same |
| 2027-01-02 | For `permits`, a file that isn't there yet is a kind of its own, and its line has the right to change and no other | Then one rule says who may save, for old and new files. Before, such a line was one to the folder without rights, and the rest was up to `desk` |
| 2027-01-02 | Making a folder, renaming and deleting are three rights, each for one name in one folder, and for `permits` such a line is a kind of its own | An app gets no more than what you named it for. Whoever may change a file can't delete it, and no folder gives any of this |
| 2027-01-02 | For `finish`, each of these is a save of nothing over the version `NOTHING` | It is done once or not at all, and a doubt is said, by rules that are proved already. `finish` stays as it is |
| 2027-01-02 | Three small apps instead of commands in the shell: `newfolder`, `rename` and `delete` | The shell has the line to everything and should do little itself. The three share one crate |
| 2027-01-02 | The shell asks before something is deleted, every time. There is no bin | An app could leave the question out. A bin needs room and a way to empty it, so it is a step of its own |
| 2027-01-02 | Only an empty folder can be deleted, and a rename stays in its folder and never replaces anything | A wrong name then costs one file at most. Moving needs a right to two folders, which comes later |
| 2027-01-02 | `rename` asks for the new name itself, instead of taking both in one line | Names can have spaces, so two in one line need quotes. The app then also needs to know only one path |
| 2027-01-02 | Owner: AMD's IOMMU now rather than later. What both makers have in common is in `hal/src/iommu.rs`, and the rest in a file for each | The rules are the same whoever made the PC, and are written once |
| 2027-01-02 | AMD's table of devices has an entry for every device that there could be, and all units share it. It takes 2 MB | A device without an entry, or with an empty one, could do anything. So one that nobody knows of, or that is plugged in later, is refused too |
| 2027-01-02 | What a device without a driver tries in vain isn't written down on AMD | Otherwise it could fill the list, and a driver's device wouldn't be caught |
| 2027-01-02 | The tests for AMD need QEMU 10.2, and are left out with a note on older ones | QEMU 8.2 never tells whom its AMD IOMMU caught, so a rogue driver would be held back but not stopped |
| 2027-01-02 | The allocator's rules are a safe crate of their own, `blocks`, and `heap` only reads and writes for it | Rattle can't prove the raw pointers, but it can prove everything that decides which memory is used. It gives out the same addresses as before |
| 2027-01-02 | The app loader's rules are the crate `elf`. What an app's file says can only lead below 1 GB from the app's start | The same limit as for its parts, so one proof covers all. Until now the tables of pointers could name any address of the container, where the kernel then refused those that weren't the app's |
| 2027-01-02 | In `tests/run.py` the crates' own tests come first, and each part is a process of its own | As threads of one Python beside compilers, the parts were at times too slow to read what Cairn sent. Then one of them failed though Cairn was right |
| 2027-01-02 | Owner: a driver for USB keyboards, before the first start on a real PC | Cairn relied on the firmware to present the keyboard as an older kind, which not every PC does |
| 2027-01-02 | The kernel starts that driver, one for each controller, and again after a crash. No app can be given a USB controller | The shell can only act on what is typed, so it couldn't bring the keyboard back |
| 2027-01-02 | Whoever has a USB controller may type, through the request TYPE | It could make up what the keyboards say anyway. So it is no right of its own, and `lines` only got one more kind of thing, with the proof run again |
| 2027-01-02 | A USB controller that the firmware still needs memory for is handed to its driver all the same, unlike other devices. It changes hands with the request START, after the firmware has let go | Firmware uses it to play an older keyboard, and USB has a way to ask it to stop. Linux makes the same exception. Until then a driver could lead the controller to the firmware's memory, and to nobody else's |
| 2027-01-02 | Without an IOMMU, USB stays with the firmware | The rule for drives holds here too. It also leaves a way back on a real PC: with VT-d off, some firmware makes the keyboard look like an older one |
| 2027-01-02 | The prompt waits up to 8 seconds for the first look at USB. Mostly it takes less than one | Then what it found can be said before the prompt, and the first thing that is typed isn't lost |
| 2027-01-02 | Hubs are included, and everything else on USB is left alone | Many PCs have hubs inside, and so do many screens and keyboards |
| 2027-01-02 | The driver is also tested on an imitation of a controller, in `usb/tests` | QEMU's have no larger tables, no firmware that holds on, and no slow keyboards behind fast hubs. Real PCs do |
| 2027-01-02 | Before the start, Cairn asks for four seconds whether something went wrong the last time. P lets the graphics chip use all memory, K leaves USB to the firmware, and V leaves the IOMMU alone. Each holds for one start | The way out of a dark picture was to switch VT-d off, and then a keyboard on USB was gone too. PCs may also count that as a change to their security, after which Windows can ask for the BitLocker key. The firmware's keyboard works at that moment, whatever fails later |
| 2027-01-02 | After P, an IOMMU that only has graphics stays as the firmware left it. Under one that has other devices too, the graphics chip is let through | Linux has the same way out (`igfx_off`). With the first, nothing changes for the picture at all |
| 2027-01-02 | A USB controller without ports for keyboards is passed over in silence | PCs can have one that is only for the fast half of some sockets. Saying that it can't be used would look like a fault |

## Third-party crates

None yet. Cryptography is allowed; list each crate here with its version and purpose.
