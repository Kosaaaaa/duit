# Plan

duit is a Rust rewrite of [ncdu](https://dev.yorhel.nl/ncdu) 2. The reference is ncdu 2.9.2: the
source at <https://code.blicky.net/yorhel/ncdu>, tag `v2.9.2`, about 6,800 lines of Zig in 16 files.
This document records what gets built, how it is split, and in which order.

## Goals

1. Drop-in compatibility with ncdu 2.9.2: flags, config file syntax, key bindings, JSON export, and
   binary export.
2. Parity first. No new features before milestone M4 is complete.
3. Scan time and peak memory at or below ncdu's, measured on the same tree.
4. One static binary without a system ncurses.

## Non-goals

- Windows. The model depends on POSIX `stat` fields (blocks, device, inode, link count).
- New flags, new file formats, or an async runtime.
- Compatibility with ncdu 1.x beyond what 2.9.2 itself accepts.

## Compatibility contract

| Surface       | Contract                                                                             |
| ------------- | ------------------------------------------------------------------------------------ |
| CLI flags     | Every flag in `ncdu.1` is accepted with the same meaning and the same default.       |
| Config file   | Same syntax: one option per line, `#` comments, `@` prefix to ignore a failing line. |
| Key bindings  | Same keys, same actions.                                                             |
| JSON export   | ncdu imports duit's output, and duit imports ncdu's. Item data is equal.             |
| Binary export | ncdu reads duit's files, and duit reads ncdu's. Decoded items are equal.             |
| Terminal UI   | Same screens, columns, and information. Not cell-for-cell identical.                 |
| Exit status   | Same success and failure conditions.                                                 |

Not covered: the wording of error messages and of `--help`, the metadata block of exports
(`progname`, `progver`, `timestamp`), and the byte layout of compressed blocks.

Where the upstream code and its man page disagree, the code decides.

## Architecture

Every producer pushes entries into a sink, and every consumer is a sink. This is the upstream design
(`sink.zig`), and it is what makes all combinations of `-f`, `-o`, and `-O` work without special
cases.

```text
 producers                 seam                 consumers

 filesystem scan  ---+                    +---> in-memory tree ---> browser
 JSON import      ---+---> Sink trait ----+---> JSON export
 binary import    ---+                    +---> binary export
 in-memory tree   ---+
```

The browser reads from one of two sources: the in-memory tree, or a binary export that is decoded
lazily block by block. A binary export of a huge tree can therefore be browsed without loading it.

### Crates

| Crate         | Ports from upstream                                                      | Depends on                  |
| ------------- | ------------------------------------------------------------------------ | --------------------------- |
| `duit-model`  | `model.zig`, `sink.zig`, `mem_sink.zig`, `mem_src.zig`                   | none                        |
| `duit-scan`   | `scan.zig`, `exclude.zig`                                                | `duit-model`                |
| `duit-format` | `json_export.zig`, `json_import.zig`, `bin_export.zig`, `bin_reader.zig` | `duit-model`                |
| `duit-tui`    | `ui.zig`, `browser.zig`, `delete.zig`, `sink.zig`                        | `duit-model`, `duit-format` |
| `duit`        | `main.zig`                                                               | all of the above            |

- `duit-model`: entry types, the `Sink` trait, the in-memory tree, hard link accounting, and size
  aggregation.
- `duit-scan`: the directory walk, `stat`, exclude patterns, kernfs detection, `CACHEDIR.TAG`, `-x`,
  and `-L`.
- `duit-format`: JSON and binary import and export, with zstd.
- `duit-tui`: scan progress, browser, info, help, delete, and shell screens.
- `duit`: option parsing, config files, mode dispatch, and the `duit` binary.

The crates are split on the seams that exist upstream. A new crate needs a second consumer.

The `duit` crate follows the uv layout: a library plus `src/bin/duit.rs`. The binary is added in M1.

## Decisions

- **Terminal: `ratatui` with `crossterm`, not ncurses.** No C dependency, static builds, and
  `TestBackend` makes the UI snapshot-testable. Cost: the ncdu look is rebuilt by hand.
- **Option parsing: a port of ncdu's own parser, not `lexopt` or `clap`.** ncdu parses arguments in
  the style of `getopt_long` with its own `Args`, and feeds config file lines through it one line at
  a time, with per-line error suppression, paired on and off flags where the last one wins, and a
  counted `-r`. `lexopt` differs at the edges: it reads a lone `-` as a positional argument, and it
  decodes option names as UTF-8. The port works on bytes and matches ncdu's messages exactly.
- **Program name: the first argument is skipped whole, unlike ncdu.** At `main.zig:510`, ncdu 2.9.2
  drops the program name with `args.next()`. If the name starts with `-`, that call returns only its
  first short option, and the rest of the name is parsed as more short options. Started as `-ncdu`,
  the way a login shell names its program, ncdu sets `-c` and then stops with
  `Unrecognized option '-d'.` while duit skips the first argument with `skip(1)` and runs the scan.
- **System calls: `rustix`.** Safe `openat`, `statat`, `fstatfs`, and directory iteration. The
  system calls of the scan need no `unsafe`, except for the one call of the next decision.
- **Directory reads on Apple platforms: `getattrlistbulk`.** It returns the names and the attributes
  of many entries in one system call, where `readdir` needs an `fstatat` for each entry, which is
  where a scan spends its time (M8). rustix does not wrap it, so `crates/duit-scan/src/directory.rs`
  calls `libc::getattrlistbulk`, the only `unsafe` system call of the scan, and parses the buffer in
  safe code. The entries come in the order of `readdir`, so the exports stay the same. Only a
  regular file and a symlink take their `stat` from it. A directory is listed with its own
  attributes, where `fstatat` reports those of what is on top of it: the root of a mounted
  filesystem, the target of a firmlink such as `/usr/local`, or a grafted disk image, which no
  attribute tells apart. So a directory gets an `fstatat`, as do the other file types, an entry with
  an error or without one of the attributes, and an entry with the data vault flag, for which
  `fstatat` fails. If the first read of a directory fails, for example on a filesystem without the
  call or in a directory that can be read but not searched, the directory is read with `readdir`.
  Other platforms read with `readdir` and `fstatat`.
- **Exclude patterns: `libc::fnmatch` behind one wrapper.** ncdu calls libc `fnmatch`. Any
  reimplementation risks different matches.
- **JSON: a hand-written streaming reader and writer.** ncdu writes non-UTF-8 name bytes raw, so
  exports are not always valid JSON and `serde_json` rejects them. Files can be gigabytes.
- **Binary format: a hand-written CBOR subset and the `zstd` crate.** The format uses a small fixed
  subset of CBOR. `zstd` binds libzstd, which is what ncdu links.
- **Tree memory: index-based arenas in safe Rust, with at most 2^32 - 1 entries, unlike ncdu.**
  Entries and names live in arenas and refer to each other by id. Budget: peak memory below ncdu's,
  the done criterion of M8. Each id is a `u32` with a `NonZero` niche, so an `Option` of an id takes
  4 bytes too. An entry takes 24 bytes, as a file without its name in ncdu: the block count in 60
  bits with the type and a flag for extended information in the same `u64`, as `Entry.Packed` in
  `model.zig`, the apparent size, the next entry, and the low 32 bits of the offset of its name. A
  name ends where the name of the next entry starts, so an entry stores no name length and the names
  no NUL byte, and the tree keeps the first entry of each 4 GiB of names, so the names have no limit
  of their own. The data of a directory (20 bytes, with its device identifier in 30 bits and its two
  error flags, as `Dir.Packed`) and of a hard link (28 bytes, with its link count in 31 bits and its
  counted flag, as `Link.Pack`) are in lists of their own, in the order of their entries, so an
  entry finds its data by a binary search instead of storing its id. The shared sizes of a
  directory, which only directories above a hard link with links elsewhere have, are in a map, and
  the extended information of `-e` is in a list sorted by entry. The first link to each inode is in
  a `hashbrown` table of link ids (4 bytes each), hashed by the device and inode of the link with
  the random keys of the standard library, as an import chooses its inodes. The lists grow like a
  `Vec`, except in the tree of a JSON export with several threads, which grows in chunks of 2^14
  items and 256 KiB of names that never move. Measured on macOS, a tree whose lists double peaks
  below the size of its data while it is not read again, as after a scan into memory, but above it,
  by the buffers that the doubling freed, once all of it is read, as that export does. ncdu has no
  limit on the number of entries. A scan or an import that would add more stops with
  `Maximum number of entries exceeded.`
- **Threads: `std::thread` with one writer, unlike ncdu.** At `scan.zig:271-293`, each ncdu thread
  reads its directory entry by entry and reports every entry to the sink itself, so the sinks lock
  what threads share. With `-t` above 1, duit threads read and `stat` directories as ncdu's do: each
  takes a directory from a mutex and condvar queue of at most 16, last in first out, and opens each
  subdirectory that it finds. It puts the subdirectory in the queue while the queue has room, and
  reads it next, depth-first on a stack of its own, when the queue is full (`tryPush` and
  `Thread.run` in `scan.zig`), so the directories that wait are few and each thread keeps one open
  for each level of its stack. A thread sends the entries of a directory in parts of at most 64 over
  a channel of 16 parts to the calling thread, so that a large directory does not wait whole in
  memory, and sends the part so far before it reads a subdirectory itself. The thread that finds a
  directory numbers it, and the calling thread keeps the parts of a directory that come before the
  part that holds it, from a thread that took it from the queue. The calling thread alone owns the
  sink, reports the entries of each directory in the order of `readdir`, and finishes a directory
  once its entries and its subdirectories are. The sinks stay single-threaded, and the tree is
  ncdu's, so `-o` writes the same export. No `rayon`, no async. The default stays one thread, as in
  ncdu, which scans depth-first without the queue. While no part arrives, the calling thread lets
  the progress handle an event every 100 ms, where ncdu's first thread handles one for each entry it
  reads. The progress shows a line for each thread, as ncdu does: the directory whose entries the
  thread reads, until it sends the last of them, and `(waiting)` while it reads none, which stands
  for ncdu reporting them. No thread reads yet when the root is created, where ncdu's first thread
  shows the root at its first event. A `-o` export with more than one thread is written from the
  tree after the scan, as in ncdu, and a root that cannot be read ends it as with one thread, where
  ncdu 2.9.2 crashes: `done` replays a tree whose root was never created at `sink.zig:265-268`. A
  `-O` export with more than one thread is written as the calling thread reports the scan, into one
  buffer as with one thread, where each ncdu thread fills a buffer of its own
  (`bin_export.zig:88-149`). The bytes of the file differ from ncdu's, and it holds the items of a
  scan with one thread.
- **Errors: plain enums, and no error crate.** Every message is ncdu's, as bytes that need not be
  UTF-8, so an error carries what the caller needs to build that message, as `ScanError` does.
- **Read errors: the directory whose `readdir` failed is marked, unlike ncdu.** At `scan.zig:283`,
  ncdu 2.9.2 calls `setReadError` on the directory taken from the scan queue, which with one thread
  is always the root, not on the directory that failed. The JSON exports of both ignore which
  directory it is, so `-o` output is the same. The binary export and the in-memory tree record the
  flag per directory, so there duit flags the directory that failed, and ncdu flags the root. The
  `-2` scan screen differs the same way: `setReadError` also stores the root as `last_error` at
  `sink.zig:139`, which `drawProgress` shows as "Warning: error scanning" (`sink.zig:380-391`). duit
  names the directory that failed there.
- **JSON import: a root that is not a directory is an error, and nesting has no depth limit, unlike
  ncdu.** At `json_import.zig:519-522`, ncdu 2.9.2 crashes on a root that is written as an array but
  whose fields make it an excluded, special, or hard-linked entry, such as
  `[{"name":"/","excluded":"pattern"}]`. duit stops with `parent item must be a directory`, the
  message for a root that is not an array. ncdu reads nested directories and values by recursion, so
  a deep enough nesting overflows its stack. duit keeps a stack of its own, on the heap and with no
  limit either, so memory grows with the depth: a 6 KB `.json.zst` of 200 million `[` takes about
  400 MB. A limit would be an error that ncdu does not have.
- **Binary import: each entry has the device of its directory, unlike ncdu.** At
  `bin_reader.zig:418`, ncdu 2.9.2 passes `ctx.stat.dev` to each entry of a directory, but that
  field holds the device of the item that it read last, which after a subdirectory is the device of
  the last item inside it. An entry without a `dev` field, which is every entry on the device of its
  parent, then gets that device. Both exports then write a directory among those entries with a
  `dev` of its own, as for a directory on another filesystem. duit gives each entry the device of
  its directory.
- **Binary import: an item that is reached twice is an error, and nesting has no depth limit, unlike
  ncdu.** ncdu follows the references between items without a check: on an entry that refers to
  itself it loops forever, on a directory that contains itself it overflows its stack, and an entry
  that two directories share is written twice. duit stops with `Error reading item X from file` at
  the second visit. An export with one thread writes each directory after its entries, so the import
  reads its items from the last to the first, and as long as each item has a lower reference than
  the one before it, duit keeps only that reference. At the first item that breaks the order, as in
  an export with several threads, duit reads the items before it again to collect the set of the
  items that it read, which from then on costs memory in proportion to the number of items. ncdu
  reads nested directories and skips nested CBOR values by recursion, and it crashes on an index
  block too short to hold the root reference. duit keeps stacks of its own, and stops with
  `Error reading from file` on that index. Those stacks are on the heap and have no limit either, so
  memory grows with the depth, as the set grows with the number of items. A limit would be an error
  that ncdu does not have.
- **Browsing a binary export: an entry that is reached twice in one directory is an error, unlike
  ncdu.** ncdu follows the references between the entries of a directory without a check when it
  opens the directory (`browser.zig:150-178`), so on an entry that refers back to one before it, it
  reads forever. duit stops with `Error reading item X from file` at the second visit, as an import
  does. Each directory is read into a tree of its own, so a directory that contains itself can be
  opened again and again, as in ncdu. When ncdu reads an item for the browser
  (`bin_reader.zig:441-485`), it leaves the value of a field that the type of the item does not use,
  such as the `asize` of a directory, unread when it is not an integer, and reads the next field
  from inside it. duit skips such a value.
- **Binary import: a block whose header holds another number is an error, unlike ncdu.** ncdu writes
  the number of each data block after its header, the same number as its entry in the index
  (`bin_export.zig:117-118,136`), but does not read it back (`bin_reader.zig:97`). Several entries
  of the index can then point at one block, and each of them costs a decompression of the same
  frame. duit stops with `Error reading item X from file` at such a block, which ncdu never writes.
- **Binary import and browsing: the block cache has ncdu's size, and there is no limit on the
  work.** As in ncdu (`bin_reader.zig:44,72-112`), duit keeps the 8 data blocks that it decompressed
  last. Items whose references rotate through more blocks than that decompress a block at each read,
  and a block can decompress to almost 16 MiB: a 12 KB export of 9 blocks and 9000 items takes about
  50 s on a debug build, and 6 s in ncdu. A limit on that work would be an error that ncdu does not
  have. The browser reads through the same cache when it opens a directory (`read_directory`), so a
  crafted export costs that work at each open. No budget separates such a file from one that ncdu
  writes: with `-t` above 8, each scan thread writes the entries of a shared parent into a block of
  its own (`bin_export.zig:394`), so a directory also rotates through more than 8 blocks, and
  `--export-block-size 16000` makes each of those blocks almost 16 MiB. duit writes a `-t` export
  from one thread into one series of blocks, as with `-t 1`, so its own exports never rotate a
  directory through a block per thread. The cache keeps ncdu's size anyway, as duit reads the
  exports of ncdu too.
- **Running a command: the shell is started by Rust's `std::process::Command`, unlike ncdu.** ncdu's
  `runCmd` (`ui.zig:655`) starts it with Zig's `std.process.Child`, which runs its own `PATH` search
  over `execve`. libc runs the search for Rust, and differs at two edges. A file without `#!` that
  `execve` rejects with `ENOEXEC` is run by `/bin/sh`, at least on macOS, where ncdu shows
  `Invalid executable`. An empty `NCDU_SHELL` fails with `No such file or directory`, where Zig
  tries each `PATH` directory itself and ncdu shows `Access denied`.
- **Deleting: a name with a NUL byte is an error, unlike ncdu.** Only an import can give a name a
  NUL byte. ncdu 2.9.2 reads each name up to its first NUL byte (`model.zig:90-97`), so `deleteItem`
  (`delete.zig:45-72`) removes the file or directory with the shorter name, which is another entry
  or one that is not in the tree. duit passes the whole name to `unlinkat` and `openat`, which fail
  with `EINVAL`, and shows `Unexpected` for a file and `BadPathName` for a directory. Removing the
  shorter name would delete what the user did not confirm. Refreshing a directory and running
  `--delete-command` cut the path at its first NUL byte, which gives ncdu's path when that byte is
  in the last name of the path.
- **Look: the `dark` and `dark-bg` schemes are duit's own, unlike ncdu.** `--color` keeps its three
  values and its default, `off`, and `off` draws what ncdu draws. From M10, `dark` and `dark-bg` no
  longer copy the `StyleAttr` table of `ui.zig`. Their colors come from the 256-color palette
  (`Color::Indexed`), which terminals without 24-bit color draw too, so duit detects nothing about
  the terminal. With them, some cells differ from ncdu's as well: the windows have rounded borders,
  a long listing has a scrollbar, and the usage bar is drawn as `eighth-block` unless
  `--graph-style` says otherwise. `dark` still draws on the background of the terminal, and
  `dark-bg` on a background of its own. The screens, the columns, the keys, and the information are
  ncdu's in every scheme, and no flag, option, or key is added. A look that differs from ncdu's is
  what the user asks for with `--color`, which is the opt-in of open question 4.
- **Panics: the terminal is restored from the panic hook.** The release profile uses
  `panic = "abort"`, so `Drop` guards do not run.
- **Code layout: a linker order file on macOS.** `crates/duit/build.rs` passes
  `crates/duit/duit.order` to the Apple linker, so the functions of the streaming paths lie on a few
  pages and their peak memory stays below ncdu's (M8). `scripts/order_file.py` writes the file from
  the functions that lldb sees each path enter. Its names hold the hash of each crate, so the file
  goes stale with a change to the code, the crate versions, or the toolchain, and `make order`
  rewrites it. The linker skips the names that it does not find, so a stale file never fails a
  build. A version bump changes the hash of every duit crate, so the header of the file names the
  version that it was written for, and the test `order_file_is_of_this_version` fails on another
  one. A file that is stale for another reason still goes unnoticed. Other linkers get no order.
- **`unsafe`: `#[expect(unsafe_code)]` plus a `SAFETY` comment.** The workspace lint warns on
  `unsafe`, and CI denies warnings.

Each of these dependencies is added to the manifest with the first code that uses it.

## Testing

ncdu is the oracle.

- **Differential tests.** A test builds a fixture tree in a temporary directory, runs `ncdu -o-` and
  `duit -o-` on it, and compares the item data. Disk usage depends on the filesystem, so the
  expected values cannot be committed: both programs run on the same machine. These tests sit behind
  a `test-ncdu` cargo feature and need ncdu 2.9.2 on `PATH`.
- **Golden files.** Exports written by the real ncdu 2.9.2 (JSON, compressed JSON, binary) are
  committed and imported by duit. These are plain files and run everywhere. ncdu writes them from a
  hand-written export rather than a scan, so that no field depends on the machine. With the same
  ncdu build, only the timestamp of the JSON exports changes when
  `crates/duit/tests/fixtures/generate.sh` writes them again.
- **Round trips.** duit writes an export, ncdu reads it, and the reverse.
- **Unit tests.** The 13 upstream `test` blocks are ported with their modules.
- **CLI tests.** `std::process::Command` with `insta` snapshots in `crates/duit/tests/it/`.
- **UI tests.** `ratatui`'s `TestBackend` with `insta` snapshots.
- **Hostile input.** The importers read untrusted files. A table of malformed inputs must produce an
  error and never a panic. The cargo-fuzz targets in `fuzz/` feed both importers arbitrary bytes.
- **Benchmarks.** `hyperfine` against ncdu on a large tree, for scan time and peak resident memory,
  recorded in `BENCHMARKS.md` from M5.

## Milestones

Each milestone ends with a working, tested command.

### M0: Scaffold

Workspace, lints, CI, and documentation. No code. Done.

### M1: Scan to JSON

- The option parser for every flag, and config files. Modes without an implementation yet (`-f`,
  `-O`, `-c`, `-t` above 1, and any run without `-o`) are rejected with a clear message. Flags that
  only change the scan progress, the browser, or the actions of M3 and M4 are parsed and have no
  effect until then, so the ncdu config files that duit falls back to keep working.
- The entry types, the sink, and a single-threaded scan with `-x`, `-L`, `-e`, exclude patterns,
  kernfs, and cache directories. `-o` writes the scan straight to the export, so the in-memory tree
  waits for M3.
- JSON export (`-o`).

Done when `duit -o- DIR` equals `ncdu -o- DIR` on the fixture trees, on Linux and macOS. Done.

### M2: Formats

- JSON import (`-f`).
- Binary export (`-O`) and the binary reader.
- zstd: `-c`, `--compress-level`, `--export-block-size`.
- Conversion between formats without a UI.

Done when round trips with ncdu pass in both directions and the malformed input table produces no
panic. Done.

### M3: Browser

- The in-memory tree (`mem_sink.zig` and the tree in `model.zig`), with hard link accounting and
  size aggregation. The browser is its first consumer.
- A read-only UI over the in-memory tree and over a binary export: navigation, sorting, columns,
  info, help, quit, colors, and every display flag.

Done when the snapshot tests pass and a manual side-by-side checklist against ncdu is complete.
Done.

### M4: Actions

- Scan progress screens: `-0`, `-1`, `-2`, `-q`.
- Refresh, delete with confirmation and `--delete-command`, and shell.
- Read-only modes (`-r`, `-rr`) and the enable and disable flags.

Done when every flag in `ncdu.1` and every key works. This is parity. Done.

### M5: Performance

Scan threads (`-t`), the memory layout decision, and benchmarks. A JSON export (`-o`) of a scan with
more than one thread is written from the in-memory tree after the scan, which needs `mem_src.zig`.

Done when scan time and peak memory are at or below ncdu's, or the gap is documented. Done.

### M6: Release

Man page, changelog, prebuilt binaries with cargo-dist for Linux and macOS, crates.io, and fuzzing.

Done when `0.1.0` is published. Done.

### M7: Publishing from CI

A `publish-crates` job in the Release workflow publishes the five crates to crates.io, as uv does.
It logs in with crates.io Trusted Publishing (`rust-lang/crates-io-auth-action`), so no API token is
stored, and it runs in a protected `release` environment. The GitHub Release does not wait for it.
Trusted Publishing needs a crate that exists already, so `0.1.0` is published by hand with an API
token. Each crate then gets a trusted publisher for `release.yml` and the `release` environment.

Done when a release after `0.1.0` publishes all five crates from the workflow. Done.

### M8: Faster and smaller than ncdu

Every case in [BENCHMARKS.md](BENCHMARKS.md) takes less time and less peak memory than in ncdu
2.9.2. This is stricter than goal 3 and than M5, whose budget allowed 1.25 times ncdu's peak memory
for the tree. No flag, option, or key is added for it, and the `-o` and `-O` output and the error
messages stay as they are. The tree uses no `unsafe` code for it, and the scan only the call to
`getattrlistbulk` on Apple platforms, without which the scans take as long as ncdu's: both programs
wait on one `fstatat` for each entry.

Done when `make bench` shows a time ratio and a peak memory ratio below 1.00 in every row. A gap
that cannot close without more `unsafe` code or without a change to the output is documented in
BENCHMARKS.md, with the profile that shows its cause, and leaves M8 open. Done.

### M9: Homebrew from CI

A `publish-homebrew` job in the Release workflow pushes a formula for the prebuilt binaries to the
tap `Kosaaaaa/homebrew-tap`, so `brew install kosaaaaa/tap/duit` installs duit on macOS and Linux.
dist writes the formula: `installers` in `dist-workspace.toml` gets `homebrew`, with a `tap`, and
`build-global-artifacts` then builds `duit.rb` with the URL and the SHA-256 of each archive. The job
is written by hand with pinned actions, like the rest of `release.yml`. The job that `dist generate`
writes runs before `announce`, but the archives are uploaded only when `announce` creates the GitHub
Release, so a formula pushed earlier points at missing files, and stays broken if `announce` fails.

`publish-crates` and `publish-homebrew` both wait for `announce` and nothing else, and run side by
side in the protected `release` environment, so one approval starts both. Neither the GitHub Release
nor the other job waits for one of them. A failed `publish-homebrew` runs again alone with
`gh run rerun --failed`, and a rerun after the formula was pushed commits nothing and succeeds. The
job pushes with a deploy key of the tap, stored as a secret of the `release` environment.

dist's formula installs `duit` and puts the other files of the archive in `share/duit`, so the job
adds a line to the formula that installs `duit.1` as a man page. dist has no option for a man page,
and the edit relies on the formula of the dist version that the workflow pins. The job runs on
macOS. Homebrew installs a formula only from a tap, so before it pushes, the job commits the formula
to its checkout of the tap, taps that checkout, and installs duit from it. It checks that the
formula has a SHA-256 for each archive and that `duit --version` and `man -w duit` work. The tap
repository and its deploy key are created by hand before the first release, as the first crates were
published by hand for M7.

Done when one run of the Release workflow for a release after `0.1.1` publishes all five crates and
the formula, and `brew install kosaaaaa/tap/duit` then installs that version with its man page.
Done.

### M10: A look of its own

With `--color dark` and `--color dark-bg`, duit is more colorful and easier to read than ncdu. It
uses what ratatui has and ncurses lacks: 256 colors, and the `Block`, `Scrollbar`, and `Clear`
widgets, which the `ratatui` build already holds, so no dependency and no feature is added.

These rules hold for every item:

- `--color off` draws every cell as in `v0.2.0`. A snapshot taken with `ColorScheme::Off` never
  changes, and a pending one is a bug in the change.
- No flag, option, or key is added, and every screen keeps its columns, their widths, and its
  information. An item names the cells that it moves.
- Every color is a `Color::Indexed` in the `Style` table of `crates/duit-tui/src/ui.rs`, and no
  other file names a color. Each style is readable in both schemes: `dark` on the background of the
  terminal, which is taken to be dark, and `dark-bg` on its own background, in a light terminal too.
- Color never carries information alone: a flag keeps its character, the selected row its
  background, and the bar its length.
- ncdu is not the oracle for a snapshot of `dark` or `dark-bg`. Such a snapshot is accepted when its
  text is that of the `off` snapshot of the same screen, apart from the cells that its item moves,
  and its styles are the ones that the item describes. The upstream code still decides everything
  else.

The items, in the order of their dependencies:

- **Palette.** The `dark` and `dark_background` columns of `Style::definition` get indexed colors:
  the header and footer bars, the selected row, keys, numbers, directories, and the titles and
  frames of windows. The selected row has a muted background on which each column keeps its own
  color. The scan progress and the delete screens use the same table and change with it. `render` in
  `crates/duit-tui/tests/it/main.rs` prints `?` for an indexed color, so it first gets a notation
  that tells every color of the table apart. `duit.1` describes the two schemes as they are.
- **Rows.** A size is colored by its unit, wherever `draw_size` draws one: dim for `B` and `KiB`,
  plain for `MiB`, and highlighted from `GiB` up, with the units of `--si` alike. A flag is colored
  by its kind: `!` and `.` as errors, `<`, `>`, and `^` as excluded, `H` as a hard link, and `e` and
  `@` dim. The item count and the modification time are dimmer than the size and the name, and
  `no mtime` is dim whatever the item count, where ncdu lets the color of the count leak into it.
  The name of an excluded entry is dim.
- **Usage bar.** Each cell of the bar takes its color from its position: green at the left, through
  yellow, to red at the right end, so only the largest entries of a directory reach red. With `dark`
  or `dark-bg` and no `--graph-style`, the bar is drawn as `eighth-block`. A `--graph-style` on the
  command line or in a config file wins, before or after `--color`. `duit.1` says so.
- **Windows.** `Window::new` draws its frame with `Block` over `Clear`: with `BorderType::Plain` for
  `off`, which gives the cells of today, and with `BorderType::Rounded` and a dim frame otherwise.
  This covers every window: quit, help, info, message, delete, and scan progress.
- **Scrollbar.** With `dark` or `dark-bg`, a listing with more rows than fit shows a `Scrollbar` in
  its last column, and its rows are one column narrower, so a long name is shortened one column
  earlier. A listing that fits does not change.
- **Header and footer.** The text of both bars stays. In the header, the mode (`[readonly]`,
  `[imported]`, `[from file]`) is a colored tag. The rule below it is drawn with `─`, the parents of
  the path are dim, and its last name has the color of a directory. In the footer, and in the footer
  of the loading screen, the labels are dim and the values highlighted, and the label of the size
  that the listing shows stays bold.

Done when no snapshot of `--color off` differs from `v0.2.0`, every screen of the browser, of the
deletion, and of the scan progress has a snapshot with `dark` and one with `dark-bg`, and a manual
checklist is complete: `dark` in a dark terminal and `dark-bg` in a dark and in a light one, at 80
by 24 and in a wide terminal, with every text readable and the selected row, the flags, and the bar
told apart.

M1 comes first because it has no UI: its output can be compared with ncdu's by a machine from the
first day.

## Open questions

1. **Config file location.** Decided: read `/etc/duit.conf` and `$XDG_CONFIG_HOME/duit/config`, or
   `$HOME/.config/duit/config` if `XDG_CONFIG_HOME` is not set. If neither exists, read ncdu's files
   (`/etc/ncdu.conf`, and the user file under `ncdu/`) instead. The fallback is all or nothing: one
   duit file, even an empty one, turns off both ncdu files.
2. **`progname` in exports.** Decided for JSON: write `duit`. ncdu 2.9.2 imports such an export, as
   the `test-ncdu` round trip in `duit-format` checks. The binary export has no metadata block, so
   it holds no `progname`: ncdu 2.9.2 reads duit's binary export, as the `test-ncdu` tests of `-O`
   in `duit` check.
3. **Invocation as `ncdu`.** Should a symlink named `ncdu` change any behavior? Proposal: no.
4. **Defaults.** Drop-in compatibility means ncdu's defaults, including one scan thread. Better
   defaults would need an explicit opt-in and wait until after M4. Decided for the look (M10):
   `--color dark` and `--color dark-bg` are that opt-in, and the default stays `off`.

## License and attribution

duit is a derived work of ncdu, which is MIT licensed. `LICENSE` carries the upstream copyright
notice next to duit's own.
