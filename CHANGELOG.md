# Changelog

## 0.3.0

Released on 2026-11-29.

`--color dark` and `--color dark-bg` give duit a look of its own, drawn with colors from the 256-color palette, which terminals without 24-bit color draw too. `--color off`, the default, draws every screen as 0.2.0 does, which is what ncdu 2.9.2 draws. No flag, option, or key is added, and every screen keeps its columns and its information. In both dark schemes:

- A size is colored by its unit: dim up to `KiB`, plain for `MiB`, and highlighted from `GiB` up. Errors, excluded entries, and hard links each have a flag color of their own, and the other flags, the item counts, the modification times, and the names of excluded entries are dim.
- Each cell of the usage bar is colored by its position, from green at the left through yellow to red at the right end, so only the largest entries of a directory reach red. Without a `--graph-style`, the bar is drawn as `eighth-block`. A `--graph-style` on the command line or in a config file wins, before or after `--color`.
- Every window (quit, help, info, message, delete, and scan progress) has a dim frame with rounded corners.
- A listing with more entries than fit on the screen has a scrollbar in its last column, and its names are shortened one column earlier to leave room for it.
- In the header, the mode (`[readonly]`, `[imported]`, `[from file]`) is a colored tag, the rule below it is drawn with `─`, and the parents of the path are dim. In the footer, the labels are dim, the values are highlighted, and the label of the size that the listing shows stays bold.
- The selected row has a muted background, on which each column keeps its own color. `dark` draws on the background of the terminal, which it takes to be dark, and `dark-bg` on a dark background of its own.

`duit.1` describes both schemes. The linker order file of the macOS binaries is regenerated for this version.

## 0.2.0

Released on 2026-11-29.

On macOS, scans read each directory with `getattrlistbulk`, which returns the names and the attributes of many entries in one system call, and take a regular file's or a symlink's `stat` from that read. Every case of the benchmark in `BENCHMARKS.md` now takes less time and less peak memory than ncdu 2.9.2, and a scan of the generated tree with `-t 1` takes less than a third of ncdu's time. The exports are the same as before. A directory whose first read fails still reads with `readdir` and `fstatat`, as does every scan on Linux.

The linker order file of the macOS binaries is regenerated for this version. A 0.1.2 build linked with the file of 0.1.0 took more peak memory than ncdu in two of the four streaming cases.

## 0.1.2

Released on 2026-11-28.

The Release workflow publishes a Homebrew formula to the tap `Kosaaaaa/homebrew-tap`, so `brew install kosaaaaa/tap/duit` installs the prebuilt binary with its man page on macOS and Linux. The `duit` binary behaves as in 0.1.1.

## 0.1.1

Released on 2026-11-28.

The Release workflow publishes the five crates to crates.io with Trusted Publishing. The `duit` binary behaves as in 0.1.0.

## 0.1.0

Released on 2026-11-28.

The first release of duit, a drop-in replacement for ncdu 2.9.2 with the same flags, keys, config files, and export formats.

- Scan a directory with ncdu's scan options, including `-x`, `-L`, `-e`, exclude patterns, and the progress screens of `-0`, `-1`, and `-2`. `-t` scans with several threads.
- Write and read ncdu's JSON export with `-o` and `-f`, with zstd compression through `-c`.
- Write ncdu's binary export with `-O`, and browse it straight from the file with `-f`.
- Browse the tree with ncdu's keys, sorting, columns, info and help screens, colors, and display flags.
- Refresh a directory with `r`, delete an entry with `d` or the `--delete-command`, and spawn a shell with `b`. `-r` and `-rr` turn these off.
- Read `/etc/duit.conf` and the user config under `duit/`, or ncdu's config files when neither exists.
- Prebuilt binaries for Linux (static, x86_64 and aarch64) and macOS (x86_64 and aarch64), with the `duit.1` man page.
