# Benchmarks

Scan time and peak memory of duit against ncdu 2.9.2, for milestone M8 in [PLAN.md](PLAN.md): less
time and less peak memory than ncdu in every case.

## Setup

- Machine: Apple M5 Max, 18 logical CPUs, 36 GiB of memory, internal SSD with APFS
- OS: macOS 27.2.1 (Darwin 27.2.0, arm64)
- Versions: ncdu 2.9.2 (Homebrew), duit 0.1.2 at the commit of this file (release profile),
  hyperfine 2.0.0
- Load: a load average of 8.9 before the run, right after `make order`, and of 7.0 right after it,
  which still counts the 8 threads of the last case.
- Runs: 3 warmup and 10 timed runs per command with `hyperfine -N`, so the caches are warm. Peak
  memory is the median of 5 runs of `/usr/bin/time -l` (`-v` on Linux), as the maximum resident set
  size.

The generated tree has 992,818 entries: a directory of 100,000 files, a tree of 1,000 directories
with 880 files each where every tenth file is a hard link (178,000 links to about 89,000 inodes,
some of them across directories), 10,000 names of 100 to 255 bytes, and a chain of 64 nested
directories. One file in 16 has data, from 1 to 1,000 bytes. The script checks that duit and ncdu
write the same entries for it before it measures anything.

Every command starts with `--ignore-config -0`, and both programs get the same flags:

- Scan into memory: `-t N --quit-after-scan TREE`
- Scan to JSON: `-t N -o /dev/null TREE`
- Scan to binary: `-t N -O /dev/null TREE`
- Import JSON into memory: `-f tree.json --quit-after-scan`, an export of the tree by ncdu
- Import binary to JSON: `-f tree.ncdu -o /dev/null`, an export of the tree by ncdu. With
  `--quit-after-scan`, both programs return before they read a binary export, because the browser
  reads it on demand, so this case converts it instead.
- A real tree, `/System/Library` (469,671 entries): `-x -t N --quit-after-scan /System/Library`

## Rerun

With [uv](https://docs.astral.sh/uv/), [hyperfine](https://github.com/sharkdp/hyperfine), ncdu 2.9.2
on `PATH`, and `/usr/bin/time` (GNU time on Linux):

```shell
make bench
```

`uvx --python '~=3.14.0' python scripts/benchmark.py --help` lists the options: another ncdu binary,
the number of runs, the values of `-t`, and the real tree. The first run generates the tree in
`target/benchmark/`, in about 40 seconds. A run takes about 20 minutes and writes the table to
`target/benchmark/results.md`.

## Results

The ratios are duit divided by ncdu, so below 1 is better for duit.

| Case                                       |       ncdu time |       duit time | Time ratio | ncdu peak RSS | duit peak RSS | RSS ratio |
| ------------------------------------------ | --------------: | --------------: | ---------: | ------------: | ------------: | --------: |
| Scan into memory, `-t 1`                   | 5.154 s ± 0.073 | 1.409 s ± 0.007 |       0.27 |      45.3 MiB |      33.9 MiB |      0.75 |
| Scan into memory, `-t 4`                   | 2.142 s ± 0.028 | 1.333 s ± 0.113 |       0.62 |      45.3 MiB |      38.7 MiB |      0.85 |
| Scan into memory, `-t 8`                   | 2.379 s ± 0.062 | 1.498 s ± 0.030 |       0.63 |      45.5 MiB |      41.6 MiB |      0.91 |
| Scan to JSON, `-t 1`                       | 4.874 s ± 0.264 | 1.561 s ± 0.214 |       0.32 |       2.7 MiB |       2.7 MiB |      0.99 |
| Scan to JSON, `-t 4`                       | 2.335 s ± 0.402 | 1.408 s ± 0.011 |       0.60 |      45.4 MiB |      43.2 MiB |      0.95 |
| Scan to JSON, `-t 8`                       | 2.391 s ± 0.127 | 1.633 s ± 0.095 |       0.68 |      45.3 MiB |      43.6 MiB |      0.96 |
| Scan to binary, `-t 1`                     | 5.008 s ± 0.045 | 1.451 s ± 0.024 |       0.29 |       4.0 MiB |       3.9 MiB |      0.98 |
| Scan to binary, `-t 4`                     | 2.177 s ± 0.029 | 1.265 s ± 0.016 |       0.58 |       5.2 MiB |       5.0 MiB |      0.97 |
| Scan to binary, `-t 8`                     | 2.330 s ± 0.083 | 1.463 s ± 0.007 |       0.63 |       7.4 MiB |       6.3 MiB |      0.85 |
| Import JSON into memory                    | 0.087 s ± 0.002 | 0.078 s ± 0.001 |       0.91 |      45.2 MiB |      33.8 MiB |      0.75 |
| Import binary to JSON                      | 0.081 s ± 0.001 | 0.068 s ± 0.000 |       0.85 |       3.4 MiB |       3.1 MiB |      0.91 |
| Scan `/System/Library` into memory, `-t 1` | 4.662 s ± 0.061 | 2.784 s ± 0.039 |       0.60 |      29.0 MiB |      22.4 MiB |      0.77 |
| Scan `/System/Library` into memory, `-t 8` | 1.728 s ± 0.026 | 1.129 s ± 0.040 |       0.65 |      29.4 MiB |      29.2 MiB |      0.99 |

## Gaps

None: every row takes less time and less peak memory than ncdu, so M8 is done. Two rows are close to
ncdu's peak memory:

- Scan of `/System/Library` with `-t 8`: 0.99, 29.2 MiB against 29.4 MiB. Its peak moves between
  runs, from 26.6 to 31.1 MiB over the runs of three builds of 0.1.0, where ncdu's stays at 29.2 to
  29.4 MiB, so another run can show it above. The heap at the end of the scan is the same as with
  `-t 1`, and the small regions of the system allocator hold memory that the threads allocated and
  the calling thread freed. A pool of the parts that the threads send did not change it.
- Scan to JSON with `-t 1`: 0.99, less than 0.1 MiB below ncdu. This scan keeps less than 1 MiB of
  heap, so its peak is mostly the code that it keeps resident, which the order file below decides.

## Changes for M8, and what did not help

- Import binary to JSON took 11.63 times ncdu's memory, for a set of the items read so far. The
  import now keeps only the last reference while each item has a lower one than the item before,
  which is the order of an export with one thread, and collects the set only at the first item that
  breaks it, as in an export with several threads.
- The JSON import reads a byte through an inlined fast path, copies the plain bytes of a string at
  once, and reuses its key buffer. The hard link accounting hashes directory identifiers with a
  multiplication and reuses its maps. Import JSON into memory went from 0.142 s to 0.079 s.
- An entry of the tree takes 24 bytes instead of 40, a directory 20 instead of 40, and a hard link
  28 instead of 32. See the Tree memory decision in PLAN.md.
- The scan threads read depth-first with a queue of 16 directories, as ncdu's do, so the directories
  that wait stay few. See the Threads decision in PLAN.md.
- The tree of a JSON export with several threads grows in chunks that never move. Measured, a tree
  whose lists double peaks above its data once all of it is read, as that export does, and below it
  otherwise, so other trees still grow like a `Vec`.
- The scans to an export with one thread and the import of a binary export to JSON keep less than 1
  MiB of heap, so their peak memory is mostly the code that they keep resident. With `vmmap` during
  the scan to JSON, 496 KiB of duit's `__TEXT` was resident, against 208 KiB of ncdu's and 32 KiB of
  its `libzstd` and `libncursesw`: the 87 functions that the scan enters take 74 KB, but they were
  spread over 28 pages of 16 KiB. On macOS, `crates/duit/build.rs` now links duit with an order
  file, `crates/duit/duit.order`, which `scripts/order_file.py` (`make order`) writes from the
  functions that lldb sees each streaming case enter, grouped by the cases that enter them. The
  resident `__TEXT` of the scan to JSON went to 176 KiB, the scan to JSON with `-t 1` from 1.10 to
  0.99, the scan to binary with `-t 1` from 1.09 to 0.98, and import binary to JSON from 1.01 to
  0.92. The names in the file hold a hash of each crate, which changes with the profile, the target,
  the versions of the crates, and the toolchain, so the file lists the names of the release build
  and of a local `dist` build for the host, and needs `make order` again after such a change, such
  as the version bump of a release. Other targets, such as `x86_64-apple-darwin`, get no order. The
  linker skips the names that it does not find, so a stale file costs memory, not a failed build.
- The binary export compresses each block into the buffer that it writes, as ncdu does, instead of
  into a buffer of its own that it then copies. The scan to binary with `-t 1` peaked at 3.74 MiB
  instead of 3.81 MiB, and with `-t 4` it went from 1.00 to 0.93 with the order file.
- On Apple platforms, a directory is read with `getattrlistbulk`, which returns the attributes of
  many entries in one system call, so a regular file and a symlink need no `fstatat`. Before it,
  each scan thread of both programs was in `fstatat` or `__getdirentries64` for 98% of the samples
  of a profile or more, in `fstatat` alone for 75% to 95%, and duit's own code took under 1%, so the
  scans took as long as ncdu's: 0.95 to 1.02 times on the generated tree, and 1.00 and 1.05 times on
  `/System/Library`, where rustix also made an `fstat`, an `fstatfs`, and an `fcntl` for each of the
  163,817 directories through `fdopendir`. The scan into memory with `-t 1` went from 4.983 s to
  1.409 s, and the scan of `/System/Library` with `-t 8` from 1.794 s to 1.129 s. That tree gains
  less, because a third of its entries are directories, which still get an `fstatat`: see the
  Directory reads decision in PLAN.md. With the `stat` of every directory taken from the read too,
  the scan of `/System/Library` with `-t 1` took 2.715 s, but the 7 directories of that tree with a
  grafted disk image on them were reported with the attributes of the directory below it. The
  exports with `-e` of this build and of the one before are the same, byte for byte without the line
  of the timestamp, on `/System/Library`, `/usr`, `/Applications`, `/Library`, `/dev`,
  `/private/var`, and the generated tree, with `-t 1` and `-t 8`.
- Measured, and left out: `fstatat` in the order of the inode numbers of a directory instead of the
  order of `readdir`, with each directory read whole first (slower with 4 threads in a separate
  program: 2.729 s ± 0.024 against 2.477 s ± 0.394, and 2.697 s against 2.101 s for the fastest
  runs), a pool of the parts that the scan threads send (no change in time or peak memory, measured
  three times), mimalloc as the global allocator (102 MiB for the scan into memory with `-t 1`,
  against 53.7 MiB at the time), reserving the whole tree up front (63 MiB against 53.7 MiB with the
  entries of 40 bytes), and `opt-level = "s"`, which kept 64 KiB less code resident before the order
  file and imported JSON 15% slower.

## Performance bugs for later

A heap or CPU profile of a build with the `profiling` profile (release with debug information and
without LTO, `cargo build --profile profiling --bin duit`) is the place to start, for example with
`sample` and `vmmap` on macOS, or `heaptrack` and `perf` on Linux.

- **The peak memory of a scan with several threads moves between runs.** See "Gaps".
- **One `fstatat` for each directory on Apple platforms.** `getattrlistbulk` lists a directory with
  its own attributes, which are not those of `fstatat` below a mount, a firmlink, or a grafted disk
  image. An `fstat` of the directory once it is open would cost no lookup of its name.
- **`readdir` and one `fstatat` for each entry on Linux.** Not measured against ncdu there.
