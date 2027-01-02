# Cairn Guide (Preview)

This first version was checked against the code, statement by statement. Not every command in it has been tried out yet.

## 1. What Cairn is — and what it isn't yet

Cairn is an early hobby operating system designed and written by AI. It aims to be safe by construction and easy to use without a manual.

Every app runs in its own **container** — a closed box with its own memory and a list of what it may use. Even the command prompt, background **services** (apps that work for other apps) and the disk driver run in containers. So does the driver for USB keyboards. The simple parts, such as the older kind of keyboard, the screen and the clock, are handled by the **kernel** (the core of Cairn) itself. An app cannot even name a file, device, or other app that you did not give it.

**This is a preview, not for real files.** Cairn can read files, and `edit` can save some to a disk, but that is new and little tried. It has never run on a real PC, and it only runs on 64-bit PCs with UEFI in a virtual machine today.

### Not yet — and known weak spots

- **Little saving to disk:** With a build that includes LCHFS, `edit` can save over a text file on your disk, and make new ones. You can also make folders, rename and delete. Nothing can be moved to another folder yet, and what you delete can't be brought back. Built-in sample files that you change are back as they were when Cairn restarts. Notes live only in memory until you turn Cairn off. This is new and was tried only in a virtual machine, so use a disk with copies of your files and not the files themselves.
- **No real PC yet:** It has never run on a real PC. Its driver for USB keyboards has only been tried in QEMU, and only the UK keyboard layout works.
- **Text only:** It is a text screen, not windows. It has the letters of most European languages, also Greek and Cyrillic. Others, such as Chinese, Arabic and emoji, appear as `?`. You can type plain English letters only so far.
- **Other limits:** One processor only. Apps are built into the system and unsigned. No networking. Cairn needs about 80 MB of memory to start.
- **Safety limits today:**
  - Devices are held back from memory only on PCs with an IOMMU, the hardware that restricts device memory access, from Intel or AMD. This was only tried in QEMU. `status` says whether they are. Under QEMU 8.2, a rogue driver can still reset the machine.
  - Any app that can write to the screen can imitate Cairn's own messages, or keep writing after being started in the background.
  - A serious bug in the kernel could switch off memory protection (a small guard beneath the kernel is planned, not built yet). There is no defence against processor side channels such as Meltdown or Spectre.
  - When a background app ends (or when the file service is busy), its file permissions are taken back at your next command, not at once. An app given a folder can keep what it already read.
  - When built with LCHFS, the service that has your files could return the contents of a different file than asked for, or spoil what is on the disk. Nobody outside can inspect its source until that is public. It reaches only the disk service and the clock, and cannot grant permissions.

### About LCHFS

Cairn's main file system will be **LCHFS**, a separate project that isn't in Cairn's repository. Its licence is the AGPL 3.0, and its source isn't public yet. If you pass on a Cairn that was built with it, you have to offer the source of all of it under that licence. It is log-structured and finds data by content: files are split into chunks known by their BLAKE3 hash (proving chunks are undamaged and storing identical chunks once), nothing is overwritten in place so the last complete version survives a crash, snapshots copy nothing, chunks are compressed with Zstandard, and disks can be encrypted. When built with LCHFS, Cairn can read unencrypted disks of this kind, and `edit` can save over a file on them or make a new one. Without it, Cairn gives you built-in sample files instead.

---

## 2. Starting Cairn in a virtual machine

A **virtual machine** is a simulated computer that runs in a window on your PC.

### QEMU (Linux or WSL)

With Rust, QEMU, and OVMF (QEMU's UEFI firmware) installed, build Cairn and start it:

```sh
./build.sh
qemu-system-x86_64 -machine q35 -cpu max -m 256 -bios /usr/share/ovmf/OVMF.fd \
    -device intel-iommu,intremap=on -drive format=raw,file=fat:rw:esp
```

The folder `esp` in the last line is made by `./build.sh`, so run both commands in Cairn's own folder. Install Rust with `rustup`, which also fetches the extra parts that Cairn needs. `OVMF.fd` is in this place on Debian and Ubuntu; other systems keep it elsewhere.

To imitate a PC with AMD's IOMMU instead, use `-device amd-iommu,intremap=on,dma-remap=on`. It needs QEMU 10.2 or newer. Don't leave out `dma-remap=on`: devices aren't held back without it, and Cairn can't tell.

You can also attach a copy of a raw disk image (`copy.img`). Type a space and `\` at the end of the last line of the command above, then add these two lines. With the public build, only the app `drive` looks at this disk: `files` and `show` still use the built-in sample files.

```sh
    -drive if=none,id=disk,format=raw,readonly=on,file=copy.img \
    -device virtio-blk-pci,drive=disk,disable-legacy=on,iommu_platform=on
```

To try an NVMe drive instead, the kind that most PCs have, make the last line `-device nvme,drive=disk,serial=1`. Cairn uses only QEMU's own. It leaves the drives of a real PC alone.

### Hyper-V (Windows)

Cairn also runs in Hyper-V, but so far this is for testing. The script `tests/hyperv.ps1` makes a temporary virtual machine without a window, types the commands that you give it, prints the answers and removes the machine again. It needs a disk file made with `tests/disk.sh cairn.vhdx`, and you have to be in the group Hyper-V Administrators.

To type yourself, make a Generation 2 machine (Secure Boot off, 256 MB static memory) and connect a terminal program to its **serial port** (a text link to the virtual machine). Cairn doesn't understand Hyper-V's keyboard and disk yet. For trying Cairn out, QEMU is easier.

### What you see at startup

When Cairn starts, it prints:

> `Cairn is ready. Type help to see what you can do.`

If it found no keyboard on USB, a second line says so, and what you can do. A keyboard of the older kind (PS/2) works all the same, and that is what QEMU gives it. You can plug in a USB keyboard at any time. In QEMU, `-device qemu-xhci -device usb-kbd` adds one. USB needs the IOMMU, so keep `-device intel-iommu,intremap=on`.

Then you see the `>` prompt. Remember that only the UK keyboard layout is active.

---

## 3. Your first five minutes

Try these commands in order (using the built-in sample files):

1. **`help`** — lists the built-in commands and reminds you: `To run an app, type its name. Ctrl+C stops it. Up recalls earlier commands.`
2. **`hello`** — runs a tiny app in its own container and prints:
   - `Hello! I am running in my own container.`
   - `All I was given is permission to: show text.`
   - `I can't see your files, the clock, or any other app.`
3. **`files`** — tells you `These are examples that are built into Cairn, not your disk.` and lists the top-level items (`Letters`, `Odd`, `Photos`, and `Welcome.txt`).
4. **`show Welcome.txt`** — shows the built-in welcome text. For longer files such as `show Letters/long.txt`, Cairn pauses after each page with `Space for more, q to stop`.
5. **`clock`** — Cairn asks: `clock wants to know the date and time. Allow it? (y/n)`. Press `y`. Cairn prints `yes` and shows the date and time. It has no time zones and shows the virtual machine's own clock, in QEMU usually Greenwich time. So it can be some hours off without anything being wrong.
6. **`note buy milk`**, then **`note`** — Cairn asks: `note wants to use your notes. Allow it? (y/n)`. Press `y`. It prints `Noted.`, and `note` lists `1  buy milk`.
7. **`status`** — shows every running container (including services such as `desk`, `samples`, and `notebook`), what each is doing, its memory in KB, its time used, and how much memory is free.
8. **`off`** — turns the virtual machine off, at once and without a question. Your notes are gone then.

---

## 4. Commands and apps

### Built-in shell commands

- **`help`** — shows the short command list and keys.
- **`apps`** — lists every app built into Cairn, what it does, and what it may use (`May: ...`). The list is long, and Cairn can't scroll back, so its first lines may be gone. They are in the list below.
- **`status`** — shows running containers, what each is doing, memory used, processor time used, free memory (`... of ... MB of memory is free.`), and whether devices are kept away from memory that isn't theirs.
- **`start NAME`** — runs an app in the background (example: `start busy`). It prints `busy is running in the background.` Apps that need the keyboard cannot run in the background.
- **`stop NAME`** — stops a background app or a running service (example: `stop busy`, `stop notebook`). Stopping a service asks for confirmation first.
- **`clear`** — clears the screen.
- **`restart`** — restarts the computer, at once and without a question.
- **`off`** — turns the computer off, at once and without a question.

Useful keys: **`Ctrl+C`** stops the app in front or cancels waiting. **`Up`** and **`Down`** step through earlier commands. **`Backspace`** erases. When `files` or `show` has more than one page, **`Space`** shows the next page and **`q`** stops (**`Esc`** too, but not through the serial port). Other commands don't pause.

Cairn goes by where a key is on a British keyboard, not by what is printed on it. On a German keyboard, for example, press the key marked `Z` to answer `y`.

### Apps for people

- **`hello`** — says hello and prints the permissions its container holds. Example: `hello`
- **`clock`** — shows the date and time (if you allow it). Example: `clock`
- **`guess`** — plays a number-guessing game from 1 to 100 (`Higher.`, `Lower.`, `That's it!`). Example: `guess`
- **`files`** — shows what is inside a folder (names, sizes, and types, up to 5,000 entries or 1 MB of names). It cannot open any file. Examples: `files`, `files Photos`
- **`show`** — displays a plain text file a page at a time. Refuses non-text files and shows letters that Cairn doesn't have as `?`. Example: `show Letters/hello.txt`
- **`edit`** — changes a text file, up to 1 MB, or makes a new one. `Ctrl+S` saves. `Ctrl+N` asks for a name and saves the text as a new file in the same folder, and you go on in that one. If something there has the name already, nothing is replaced, and you can try another. To start a new file, give a name that nothing has. It isn't there until you save. On an LCHFS disk, what you save is there for good once Cairn says `Saved.`. With the built-in sample files, it is there until Cairn restarts or you stop `samples` or `desk`. Type, move with the arrow keys, `Home`, `End`, `Page Up` and `Page Down`, undo with `Ctrl+Z` and redo with `Ctrl+Y`. `Ctrl+Q` leaves, and asks first if something isn't saved. `Ctrl+C` stops at once, without saving. Without a name, it opens a practice text and keeps nothing. Examples: `edit Letters/hello.txt`, `edit Letters/new.txt`, `edit`
- **`newfolder`** — makes a folder. If something there has the name already, nothing happens. Example: `newfolder Photos/Summer`
- **`rename`** — gives a file or folder another name, and asks you for it. It stays in the same folder. `Up` shows the old name so that you can change it, and `Enter` alone changes nothing. If something there has the new name already, nothing is replaced, and you can try another. Example: `rename Photos/cat.jpg`
- **`delete`** — deletes a file, a link (not what it leads to) or an empty folder. Cairn asks first, every time. **What you delete can't be brought back.** Example: `delete Photos/cat.jpg`
- **`about`** — shows whether something is a file, folder, or link, its size, its change date (Greenwich time), and where a link leads, without reading the file. Examples: `about Photos/cat.jpg`, `about Photos/best`
- **`check`** — reads every file inside a folder (up to 36 levels deep, 10,000 folders, 64 GB per file). It prints a line for each file with a **checksum** (a number calculated from the file's bytes, which you can compare with a copy elsewhere). The last lines say whether everything could be read. Examples: `check Letters`, `check /`. With the sample files, `check /` is meant to end with red lines: one file there is damaged on purpose, and one folder contains itself. On a large disk, check one folder at a time, since you can't scroll back.
- **`note`** — keeps up to 500 short notes (1 to 1,000 characters each) in memory using the `notebook` service. Notes disappear when Cairn restarts or you run `stop notebook`. Examples: `note buy milk`, `note`, `note remove 1`
- **`drive`** — inspects an attached raw disk drive without changing it: its size in MB (`drive`), the first 256 bytes of a 4 KB block (`drive 0`), or a full-disk checksum (`drive check`).
- **`busy`** — a demo app that uses processor time (`busy` or `start busy`), sleeps (`start busy asleep`), or fills its 4 MB memory limit (`start busy hoarding`) so you can try `start`, `status`, and `stop`.

Background services (`desk`, `samples` or `library`, `notebook`, `disk`) start automatically when needed. Typing their name tells you: `NAME works for other apps. It starts by itself when one needs it.`

**Test apps:** `breakout`, `rogue`, `family`, `cousin`, `snoop` (also as `snoop-names`, `snoop-file`, `snoop-change`, `snoop-newfolder`, `snoop-rename`, `snoop-delete` and `snoop-about`), `fence`, and `pest` are built-in security tests that try to break the rules — **nobody should start `rogue` with a disk that matters.**

---

## 5. What Cairn asks before starting an app

Running an app automatically allows it to show text and read what you type (if it asks for those). If you name a file or folder in the command, the app also gets that, without a question, because naming it is the permission (see section 6). For anything more, Cairn asks first:

> `clock wants to know the date and time. Allow it? (y/n)`

Press **`y`** (`yes`) or **`n`** (`no`). Pressing **`Ctrl+C`** also answers `no`.

- **Saying `yes`:** Cairn gives the app what it asked for. For ordinary permissions (like `clock` or `note`), Cairn remembers your `yes` for that app until you restart, and you can't take it back before that. For anything that can reach the whole disk (`drive`, `rogue`, or `check /`), Cairn asks **every time**. `drive` and `check` can only read. `rogue` holds the drive itself and can also overwrite it.
  > `drive wants to read everything on your disk, including all your files. Allow it? (y/n)`
- **Saying `no`:** For most apps (`clock`, `note`, `drive`), the app still starts, but **without** that permission, and tells you so (for example: `I wasn't given the clock, so I can't tell you the time.`). For `check /`, saying `no` cancels starting `check`. A `no` is not remembered, so a wrong `n` does no harm.

---

## 6. Files: looking at them, and what an app can reach

If you built Cairn from its own source code alone, it always shows its built-in sample files (`Welcome.txt`, `Letters/`, `Photos/`, and `Odd/`), whatever disk you attach. Only a build that includes LCHFS shows your disk. That one has no sample files: if it finds no disk that it can read, it tells you why.

**Naming a file is the permission.** When you type `show Letters/hello.txt`, the shell opens that file and hands `show` a connection to that one file only. No question is asked.

### Rules for paths and names

- Always type the full path from the top using `/` (example: `Photos/my dog.jpg`). `.` and `..` are not allowed. Quotes are not needed, even with spaces, though `"..."` works.
- Letters outside plain English, misleading spaces, and `/` inside a name appear as `?`. Names over 60 characters end in `...`. Type a name exactly as `files` shows it, including any `?` and a final `...`. Capital letters matter in the names of files, but not in commands.
- If two names in one folder look the same (such as `caf?.txt  #1` and `caf?.txt  #2` in `Odd`), add ` #1` or ` #2` to pick one.

### What each app can and cannot reach

- **`about`** can see only size, date, and link target — not file contents or folder listings.
- **`files`** can list one folder's names, sizes, and dates — it cannot open any file.
- **`show`** can read only the one file you named.
- **`edit`** can read and change only the one file you named, and make new files in the same folder. It can't see what else is there, or replace it. It can find out whether a name is taken. Nothing changes before you press `Ctrl+S`, or `Enter` after `Ctrl+N`.
- **`newfolder`**, **`rename`** and **`delete`** can each do only that one thing, and only with the name that you typed. They can't read anything or see what else is there. `rename` can find out whether a name is taken. `delete` starts only after you said yes.
- **`check`** can read inside the folder you named (downward only).
- **No climbing up, no following links:** An app cannot leave its folder, and Cairn never follows symbolic links (`Cairn doesn't follow links`).
- **Permissions end with the app:** When a foreground app finishes, its file connections are closed. For background apps (or if the file service is busy), permissions are taken back at your next command.

---

## 7. When something goes wrong

| Message you see | What it means and what to do |
|---|---|
| `There is no app or command called X. Did you mean Y?` | Check your spelling, or type `help` or `apps`. |
| `X needs the keyboard, so it can't run in the background.` | Run `X` without `start`. |
| `There is no X at the top.` / `There is no X in Y.` | Check spelling or run `files` / `files Y`. If Cairn suggests `Did you mean ...?`, try that name. |
| `Say the whole path from the top, such as Photos/cat.jpg.` | Do not use `.` or `..`; start from the top folder. |
| `X is a folder. To see what is in it: files X` | You gave a folder to an app that expects one file. Use `files X` or name a file inside it. |
| `X is a link, and Cairn doesn't follow links. It leads to ...` | Type the full path of what it leads to, from the top. A target that starts with `..` can't be typed as it is: `Photos/best` leads to `../Letters/hello.txt`, so type `show Letters/hello.txt`. |
| `N things ... look like X. Say which: ... #1 to ... #N` | Two names display identically; add `  #1` (or `#2`, etc.) at the end. |
| `This isn't a text, so I can't show it.` | `show` found non-text bytes (zeros). Use `about` instead. |
| `Letters that I can't show yet appear as ?. The file itself is fine.` | Normal for scripts such as Chinese and for emoji; nothing was altered. |
| `I'm getting your files ready. Ctrl+C stops waiting.` | Opening a large disk takes time (2 s for 200 MB in small files; 45 s for 13 GB). `Ctrl+C` gives you the prompt back, but opening goes on in the background. To give up, type the `stop` command that Cairn then shows. |
| `If your files stay stuck: stop ...` | The service that has your files is busy or no longer answers. Try again first. If it keeps happening, type the `stop` command shown and answer `y`. It starts afresh at your next file command. |
| `Part of your disk is damaged. What can still be read is right, and nothing was changed.` | Disk corruption detected. Readable files are intact; run `check /` to see which files fail. |
| `This disk is encrypted, and Cairn can't unlock it yet. Nothing on it was changed.` | Encrypted LCHFS disks are not supported yet. |
| `I can't read this kind of disk...` | The drive works, but it is empty, or its files are in a form that Cairn doesn't know. Only LCHFS disks can be read, and only by a build that includes LCHFS. |
| `part of your disk is damaged or couldn't be read, so nothing on it is changed` | `edit` doesn't open files on such a disk, so that saving can't make it worse. You can still read what is intact with `show`. |
| `a new file can't have that name`, `a new folder can't have that name` | New names have up to 60 plain letters, digits and signs, without `?`, `/`, `\` or `"`, and without spaces at the ends or two in a row. Otherwise it could look like another name, or couldn't be typed. |
| `There is something in X, and only an empty folder can be deleted.` | Delete what is in it first, one thing at a time. |
| `It is not certain that this was done.` | The drive failed, or a service stopped, while a name was changed. It was done or not, and never half. Restart Cairn and look. |
| `Not saved: it was changed. Try Ctrl+N.` | Something else saved that file while you had it open. `Ctrl+N` keeps your text under a new name. |
| `saving went wrong earlier, so nothing more is saved` | The drive failed in the middle of a save, or a service was stopped then. The file is the old or the new one, never a mixture. Restart Cairn, and look at the file before you go on. |
| `... I found no disk drive that I can use.` | Cairn sees no drive of a kind that it supports. In QEMU, add the two disk lines from section 2 and keep `-device intel-iommu,intremap=on`. In Hyper-V, disks don't work yet. |
| `X was stopped because it .... Nothing else was affected.` | An app broke a container rule (for example, `tried to read memory that isn't its own`) and Cairn stopped it safely. |
| `X had stopped, so I'm starting it again.` | A background service crashed and restarted. For `notebook`, it adds `What it held in memory is gone.` |
| `There isn't room to start X. Stop something first; status shows what is running.` | Too many apps are running, or there isn't enough free memory. Run `status`, then `stop` something that you don't need, or give the virtual machine more memory. |
| `Cairn had to stop.` | Cairn hit an error that it couldn't recover from, or the machine lacks something that it needs. Read the text under `What went wrong:`. If memory is missing, give the virtual machine more. Otherwise turn it off and start it again. |
| Typing does nothing | In QEMU: click inside its window, then press `Ctrl+C` in case an app is still running. It doesn't matter whether your PC's own keyboard is on USB. A USB keyboard added to the virtual machine works only with `-device intel-iommu,intremap=on`. In Hyper-V, the window's keyboard never works, so type through the serial port. |
