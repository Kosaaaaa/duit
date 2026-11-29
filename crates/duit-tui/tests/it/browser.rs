use std::env;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs::{self, File, Permissions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use duit_format::{BinaryReader, import};
use duit_model::{DirectoryId, EntryKind, EntryType, MemorySink, Stat, Tree};
use duit_tui::{
    Action, Browser, BrowserOptions, ColorScheme, GraphStyle, Key, SharedColumn, SortColumn,
    SortOrder,
};
use insta::assert_snapshot;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;

use crate::render;

const SOURCE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../duit/tests/fixtures/source.json"
));

const HIDDEN: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"/data","asize":4096,"dsize":4096},
{"name":".big","asize":40960,"dsize":40960},
{"name":"backup~","asize":8192,"dsize":8192},
{"name":"notes.txt","asize":10240,"dsize":10240},
{"name":"a-very-long-file-name.txt","asize":2048,"dsize":4096},
[{"name":"photos","asize":4096,"dsize":4096},{"name":"a.jpg","asize":20480,"dsize":20480}],
[{"name":".config","asize":4096,"dsize":4096},{"name":"settings","asize":512,"dsize":4096,"ino":7,"hlnkc":true,"nlink":2}],
{"name":"settings-link","asize":512,"dsize":4096,"ino":7,"hlnkc":true,"nlink":2},
{"name":"node_modules","excluded":"pattern"},
{"name":"mnt","excluded":"otherfs"},
{"name":"proc","excluded":"kernfs"}]]"#;

const GRAPH: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"/graph","asize":0,"dsize":0},
{"name":"a","asize":45056,"dsize":45056},
{"name":"b","asize":30720,"dsize":30720},
{"name":"c","asize":12288,"dsize":12288},
{"name":"d","asize":4096,"dsize":4096},
{"name":"e","asize":512,"dsize":512},
{"name":"f","asize":0,"dsize":0}]]"#;

const MTIME: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"/mtime","asize":4096,"dsize":4096,"mtime":1704103200},
[{"name":"old","asize":4096,"dsize":4096,"mtime":1704189600},{"name":"new.txt","asize":100,"dsize":4096,"mtime":1704362400}],
{"name":"early.txt","asize":100,"dsize":4096,"mtime":1704276000},
{"name":"latest.txt","asize":100,"dsize":4096,"mtime":1704535200},
{"name":"nomtime","asize":100,"dsize":4096,"uid":1000},
{"name":"plain","asize":100,"dsize":4096}]]"#;

const NAMES: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"/names","asize":0,"dsize":0},
{"name":"file10","asize":10,"dsize":4096},
{"name":"file9","asize":10,"dsize":4096},
{"name":"File2","asize":10,"dsize":4096},
[{"name":"dir","asize":10,"dsize":4096}],
{"name":"zfs","excluded":"otherfs"},
{"name":"apattern","excluded":"pattern"}]]"#;

const ROWS: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"/rows","asize":0,"dsize":0},
{"name":"huge","asize":2199023255552,"dsize":2199023255552},
{"name":"large","asize":5368709120,"dsize":5368709120},
{"name":"medium","asize":10485760,"dsize":10485760,"mtime":1704103200},
[{"name":"small","asize":4096,"dsize":4096},{"name":"a","asize":8192,"dsize":8192},{"name":"b","asize":8192,"dsize":8192}],
[{"name":"unreadable","asize":4096,"dsize":4096,"read_error":true}],
[{"name":"partial","asize":4096,"dsize":4096},[{"name":"inner","asize":4096,"dsize":4096,"read_error":true}]],
[{"name":"empty","asize":4096,"dsize":4096}],
{"name":"link","asize":4096,"dsize":4096,"ino":7,"hlnkc":true,"nlink":2},
{"name":"tiny","asize":512,"dsize":512},
{"name":"socket","asize":0,"dsize":0,"notreg":true},
{"name":"node_modules","excluded":"pattern"},
{"name":"mnt","excluded":"otherfs"},
{"name":"proc","excluded":"kernfs"}]]"#;

const LINKS: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"/links","asize":4096,"dsize":4096},
{"name":"a","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"b","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"c","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"d","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"e","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"f","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"g","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"h","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
[{"name":"sub","asize":4096,"dsize":4096},
{"name":"y","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"a-file-name-that-is-long-enough-to-be-shortened-in-the-window","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11},
{"name":"x","asize":100,"dsize":4096,"ino":9,"hlnkc":true,"nlink":11}]]]"#;

fn tree_of(input: &[u8], extended: bool) -> Tree {
    let mut sink = MemorySink::new(extended);
    import(&mut sink, input, &[]).expect("input is imported");
    sink.finish(&mut |_, _| {})
}

fn item_counts(counts: &[(&str, usize)]) -> String {
    let mut export =
        String::from(r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},[{"name":"/items"},"#);
    for (name, count) in counts {
        let _ = write!(export, r#"[{{"name":"{name}"}}"#);
        for index in 0..*count {
            let _ = write!(export, r#",{{"name":"{index}"}}"#);
        }
        export.push_str("],");
    }
    export.push_str(r#"{"name":"file"}]]"#);
    export
}

fn root(tree: &Tree) -> DirectoryId {
    tree.root().expect("tree has a root")
}

fn subdirectory(tree: &Tree, name: &[u8]) -> DirectoryId {
    tree.entries(root(tree))
        .find(|&entry| tree.name(entry) == name)
        .and_then(|entry| match tree.entry(entry).kind {
            EntryKind::Directory(directory) => Some(directory),
            EntryKind::HardLink(_)
            | EntryKind::Regular
            | EntryKind::NonRegular
            | EntryKind::Special(_) => None,
        })
        .expect("directory exists")
}

fn imported() -> BrowserOptions {
    BrowserOptions {
        imported: true,
        can_delete: false,
        can_shell: false,
        can_refresh: false,
        ..BrowserOptions::default()
    }
}

fn screen(
    tree: &Tree,
    directory: DirectoryId,
    options: &BrowserOptions,
    keys: &[Key],
    size: (u16, u16),
) -> String {
    let browser = Browser::new(tree, directory, options, &mut |_| {});
    run(browser, tree.clone(), options, keys, size, None)
}

fn command_screen(
    tree: &Tree,
    options: &BrowserOptions,
    keys: &[Key],
    stat: Option<Stat>,
) -> String {
    let browser = Browser::new(tree, root(tree), options, &mut |_| {});
    run(browser, tree.clone(), options, keys, (80, 12), stat)
}

fn file_screen(fixture: &str, options: &BrowserOptions, keys: &[Key], size: (u16, u16)) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../duit/tests/fixtures")
        .join(fixture);
    let file = File::open(path).expect("export is opened");
    let reader = BinaryReader::open(file).expect("index is read");
    let (browser, tree) = Browser::open(reader, options, &mut |_| {})
        .expect("root is read")
        .expect("root is a directory");
    run(browser, tree, options, keys, size, None)
}

fn run(
    mut browser: Browser,
    mut tree: Tree,
    options: &BrowserOptions,
    keys: &[Key],
    (width, height): (u16, u16),
    stat: Option<Stat>,
) -> String {
    let mut options = options.clone();
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal opens");
    terminal
        .draw(|frame| browser.draw(frame, &tree, &options))
        .expect("browser draws");
    let mut keys = keys.iter().copied();
    while let Some(key) = keys.next() {
        let action = browser
            .key_input(&mut tree, &mut options, key, height, &mut |_| {})
            .expect("key is handled");
        if action == Action::Delete {
            let root = tree.name(tree.directory(root(&tree)).entry);
            assert!(
                Path::new(OsStr::from_bytes(root)).starts_with(env::temp_dir()),
                "deletes only in a temporary directory"
            );
            if !options.delete_command.is_empty() {
                browser
                    .delete_command(&mut tree, &options, &mut |command, _| {
                        assert!(command.status().expect("command runs").success());
                        stat
                    })
                    .expect("tree takes the entry");
                browser.load_directory(&tree, &options, &mut |_| {});
                terminal
                    .draw(|frame| browser.draw(frame, &tree, &options))
                    .expect("browser draws");
                continue;
            }
            let mut waiting = false;
            browser.delete(&mut tree, &mut |deletion, tree, block| {
                if block {
                    terminal
                        .draw(|frame| deletion.draw(frame, tree, &options))
                        .expect("deletion draws");
                    if let Some(key) = keys.next() {
                        deletion.key_input(key);
                    } else {
                        waiting = true;
                        deletion.key_input(Key::Char('q'));
                    }
                }
            });
            if waiting {
                return render(&terminal);
            }
            browser.load_directory(&tree, &options, &mut |_| {});
        }
        terminal
            .draw(|frame| browser.draw(frame, &tree, &options))
            .expect("browser draws");
    }
    render(&terminal)
}

fn redact_times(screen: &str) -> String {
    const MASK: &[u8] = b"dddd-dd-dd dd:dd:dd +dddd";
    let mut screen = screen.as_bytes().to_vec();
    let mut start = 0;
    while start + MASK.len() <= screen.len() {
        let matches = screen[start..start + MASK.len()]
            .iter()
            .zip(MASK)
            .all(|(&byte, &mask)| match mask {
                b'd' => byte.is_ascii_digit(),
                b'+' => byte == b'+' || byte == b'-',
                _ => byte == mask,
            });
        if matches {
            screen[start + 11..start + MASK.len()].copy_from_slice(b"HH:MM:SS +ZZZZ");
            start += MASK.len();
        } else {
            start += 1;
        }
    }
    String::from_utf8(screen).expect("screen is UTF-8")
}

#[test]
fn default_columns() {
    let tree = tree_of(SOURCE, false);
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &[], (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 KiB             [####       ] /empty                                    "
    "    4.0 KiB             [####       ]  README.md                                "
    "H   4.0 KiB             [####       ]  also-linked                              "
    "    0.0   B             [           ]  sparse                                   "
    "    0.0   B             [           ]  raw \xFF\xFE                             "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    ">   0.0   B             [           ] /mnt                                      "
    "    0.0   B             [           ]  broken                                   "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn shared_column_unique() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        shared_column: SharedColumn::Unique,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB U  12.0 KiB [###########] /src                                      "
    "!   4.0 KiB U   4.0 KiB [####       ] /unreadable                               "
    "e   4.0 KiB U   4.0 KiB [####       ] /empty                                    "
    "    4.0 KiB U   4.0 KiB [####       ]  README.md                                "
    "H   4.0 KiB U   4.0 KiB [####       ]  also-linked                              "
    "    0.0   B             [           ]  sparse                                   "
    "    0.0   B             [           ]  raw \xFF\xFE                             "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    ">   0.0   B             [           ] /mnt                                      "
    "    0.0   B             [           ]  broken                                   "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn shared_column_off() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        shared_column: SharedColumn::Off,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB [###########] /src                                                  "
    "!   4.0 KiB [####       ] /unreadable                                           "
    "e   4.0 KiB [####       ] /empty                                                "
    "    4.0 KiB [####       ]  README.md                                            "
    "H   4.0 KiB [####       ]  also-linked                                          "
    "    0.0   B [           ]  sparse                                               "
    "    0.0   B [           ]  raw \xFF\xFE                                         "
    "    0.0   B [           ]  quote " backslash \ tab \x09 control \x01 é          "
    "@   0.0   B [           ]  socket                                               "
    "^   0.0   B [           ] /proc                                                 "
    "<   0.0   B [           ]  node_modules                                         "
    ">   0.0   B [           ] /mnt                                                  "
    "    0.0   B [           ]  broken                                               "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn si_apparent_size() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        si: true,
        show_blocks: false,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "    9.4 kB S 300.0  B [           ] /src                                        "
    "!   4.1 kB            [           ] /unreadable                                 "
    "e   4.1 kB            [           ] /empty                                      "
    "    1.2 kB            [           ]  README.md                                  "
    "H 300.0  B            [           ]  also-linked                                "
    "    1.0 MB            [###########]  sparse                                     "
    "    2.0  B            [           ]  raw \xFF\xFE                               "
    "    1.0  B            [           ]  quote " backslash \ tab \x09 control \x01 é"
    "@   0.0  B            [           ]  socket                                     "
    "^   0.0  B            [           ] /proc                                       "
    "<   0.0  B            [           ]  node_modules                               "
    ">   0.0  B            [           ] /mnt                                        "
    "    0.0  B            [           ]  broken                                     "
    "                                                                                "
    "                                                                                "
    " Total disk usage:  32.8 kB  *Apparent size:   1.1 MB   Items: 15               "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRR##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn hidden_shown() {
    let tree = tree_of(HIDDEN.as_bytes(), false);
    let options = BrowserOptions {
        can_delete: false,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 14)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [readonly]"
    "--- /data ----------------------------------------------------------------------"
    "   40.0 KiB             [###########]  .big                                     "
    "   24.0 KiB             [######     ] /photos                                   "
    "   10.0 KiB             [##         ]  notes.txt                                "
    "    8.0 KiB             [##         ]  backup~                                  "
    "    8.0 KiB S   4.0 KiB [##         ] /.config                                  "
    "    4.0 KiB             [#          ]  a-very-long-file-name.txt                "
    "H   4.0 KiB             [#          ]  settings-link                            "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    ">   0.0   B             [           ] /mnt                                      "
    "                                                                                "
    "*Total disk usage:  98.0 KiB   Apparent size:  92.5 KiB   Items: 12             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn hidden_hidden() {
    let tree = tree_of(HIDDEN.as_bytes(), false);
    let options = BrowserOptions {
        show_hidden: false,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- /data ----------------------------------------------------------------------"
    "   24.0 KiB [######     ] /photos                                               "
    "   10.0 KiB [##         ]  notes.txt                                            "
    "    4.0 KiB [#          ]  a-very-long-file-name.txt                            "
    "H   4.0 KiB [#          ]  settings-link                                        "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  98.0 KiB   Apparent size:  92.5 KiB   Items: 12             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn graph_eighth_block_percent() {
    let tree = tree_of(GRAPH.as_bytes(), false);
    let options = BrowserOptions {
        show_percent: true,
        graph_style: GraphStyle::EighthBlock,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /graph ---------------------------------------------------------------------"
    "   44.0 KiB [ 48.6% ███████████]  a                                             "
    "   30.0 KiB [ 33.1% ███████▌   ]  b                                             "
    "   12.0 KiB [ 13.3% ███        ]  c                                             "
    "    4.0 KiB [  4.4% █          ]  d                                             "
    "  512.0   B [  0.6% ▏          ]  e                                             "
    "    0.0   B [  0.0%            ]  f                                             "
    "*Total disk usage:  90.5 KiB   Apparent size:  90.5 KiB   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn graph_half_block() {
    let tree = tree_of(GRAPH.as_bytes(), false);
    let options = BrowserOptions {
        graph_style: GraphStyle::HalfBlock,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /graph ---------------------------------------------------------------------"
    "   44.0 KiB [███████████]  a                                                    "
    "   30.0 KiB [███████▌   ]  b                                                    "
    "   12.0 KiB [███        ]  c                                                    "
    "    4.0 KiB [█          ]  d                                                    "
    "  512.0   B [           ]  e                                                    "
    "    0.0   B [           ]  f                                                    "
    "*Total disk usage:  90.5 KiB   Apparent size:  90.5 KiB   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn percent_without_graph() {
    let tree = tree_of(GRAPH.as_bytes(), false);
    let options = BrowserOptions {
        show_percent: true,
        show_graph: false,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /graph ---------------------------------------------------------------------"
    "   44.0 KiB [ 48.6%]  a                                                         "
    "   30.0 KiB [ 33.1%]  b                                                         "
    "   12.0 KiB [ 13.3%]  c                                                         "
    "    4.0 KiB [  4.4%]  d                                                         "
    "  512.0   B [  0.6%]  e                                                         "
    "    0.0   B [  0.0%]  f                                                         "
    "*Total disk usage:  90.5 KiB   Apparent size:  90.5 KiB   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn item_count() {
    let tree = tree_of(
        item_counts(&[("few", 3), ("thousands", 1234), ("many", 12345)]).as_bytes(),
        false,
    );
    let options = BrowserOptions {
        show_item_count: true,
        sort_column: SortColumn::Items,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 7)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /items ---------------------------------------------------------------------"
    "    0.0   B [           ] 12,345 /many                                          "
    "    0.0   B [           ]  1,234 /thousands                                     "
    "    0.0   B [           ]      3 /few                                           "
    "    0.0   B [           ]         file                                          "
    "*Total disk usage:   0.0   B   Apparent size:   0.0   B   Items: 13,586         "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn mtime() {
    let tree = tree_of(MTIME.as_bytes(), true);
    let options = BrowserOptions {
        show_mtime: true,
        sort_column: SortColumn::Mtime,
        sort_order: SortOrder::Ascending,
        ..imported()
    };
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &[], (80, 8))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /mtime ---------------------------------------------------------------------"
    "    4.0 KiB [########   ]                   no mtime  nomtime                   "
    "    4.0 KiB [########   ]  2024-01-03 HH:MM:SS +ZZZZ  early.txt                 "
    "    8.0 KiB [###########]  2024-01-04 HH:MM:SS +ZZZZ /old                       "
    "    4.0 KiB [########   ]  2024-01-06 HH:MM:SS +ZZZZ  latest.txt                "
    "    4.0 KiB [########   ]                   no mtime  plain                     "
    "*Total disk usage:  28.0 KiB   Apparent size:   8.5 KiB   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn mtime_parent_row() {
    let tree = tree_of(MTIME.as_bytes(), true);
    let options = BrowserOptions {
        show_mtime: true,
        ..imported()
    };
    let old = subdirectory(&tree, b"old");
    assert_snapshot!(redact_times(&screen(&tree, old, &options, &[], (80, 5))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /mtime/old -----------------------------------------------------------------"
    "                           2024-01-04 HH:MM:SS +ZZZZ /..                        "
    "    4.0 KiB [###########]  2024-01-04 HH:MM:SS +ZZZZ  new.txt                   "
    "*Total disk usage:   8.0 KiB   Apparent size:   4.1 KiB   Items: 1              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_name_bytes_directories_first() {
    let tree = tree_of(NAMES.as_bytes(), false);
    let options = BrowserOptions {
        sort_column: SortColumn::Name,
        sort_order: SortOrder::Ascending,
        sort_natural: false,
        sort_directories_first: true,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /names ---------------------------------------------------------------------"
    "e   4.0 KiB [###########] /dir                                                  "
    ">   0.0   B [           ] /zfs                                                  "
    "    4.0 KiB [###########]  File2                                                "
    "<   0.0   B [           ]  apattern                                             "
    "    4.0 KiB [###########]  file10                                               "
    "    4.0 KiB [###########]  file9                                                "
    "*Total disk usage:  16.0 KiB   Apparent size:  40.0   B   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_name_natural_descending() {
    let tree = tree_of(NAMES.as_bytes(), false);
    let options = BrowserOptions {
        sort_column: SortColumn::Name,
        sort_order: SortOrder::Descending,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /names ---------------------------------------------------------------------"
    ">   0.0   B [           ] /zfs                                                  "
    "    4.0 KiB [###########]  file10                                               "
    "    4.0 KiB [###########]  file9                                                "
    "e   4.0 KiB [###########] /dir                                                  "
    "<   0.0   B [           ]  apattern                                             "
    "    4.0 KiB [###########]  File2                                                "
    "*Total disk usage:  16.0 KiB   Apparent size:  40.0   B   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn subdirectory_cursor() {
    let tree = tree_of(SOURCE, false);
    let src = subdirectory(&tree, b"src");
    assert_snapshot!(screen(&tree, src, &imported(), &[Key::Down], (80, 6)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project/src -----------------------------------------------------"
    "                          /..                                                   "
    "    8.0 KiB [###########]  main.rs                                              "
    "H   4.0 KiB [########   ]  linked                                               "
    "*Total disk usage:  16.0 KiB   Apparent size:   9.2 KiB   Items: 2              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn scroll_to_cursor() {
    let tree = tree_of(SOURCE, false);
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &[Key::Down; 9], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "    0.0   B             [           ]  sparse                                   "
    "    0.0   B             [           ]  raw \xFF\xFE                             "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "^   0.0   B             [           ] /proc                                     "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn narrow_terminal() {
    let tree = tree_of(HIDDEN.as_bytes(), true);
    let options = BrowserOptions {
        show_hidden: false,
        show_item_count: true,
        show_mtime: true,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (31, 9)), @r#"
    "duit [VERSION] ~ Use the [imported]"
    "--- /data ---------------------"
    "   24.0 KiB      1 /photos     "
    "   10.0 KiB         notes.txt  "
    "    4.0 KiB         a-ve....txt"
    "H   4.0 KiB         sett...link"
    "                               "
    "                               "
    "*Total disk usage:  98.0 KiB   "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ...............................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ...............................
    ...............................
    ...............................
    ...............................
    ...............................
    R##################RRRRRRRRRRRR
    "#);
}

#[test]
fn page_down_to_end() {
    let tree = tree_of(SOURCE, false);
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &[Key::PageDown; 3], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "@   0.0   B             [           ]  socket                                   "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    ">   0.0   B             [           ] /mnt                                      "
    "    0.0   B             [           ]  broken                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn end_page_up() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::End, Key::Down, Key::PageUp, Key::Up];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "    0.0   B             [           ]  raw \xFF\xFE                             "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn home() {
    let tree = tree_of(SOURCE, false);
    let mut keys = vec![Key::Char('j'); 9];
    keys.extend([Key::Home, Key::Char('k')]);
    assert_eq!(
        screen(&tree, root(&tree), &imported(), &keys, (80, 8)),
        screen(&tree, root(&tree), &imported(), &[], (80, 8))
    );
}

#[test]
fn enter_parent_restores_view() {
    let tree = tree_of(SOURCE, false);
    let keys = [
        Key::Char('j'),
        Key::Char('j'),
        Key::Char('k'),
        Key::Char('l'),
        Key::Char('h'),
    ];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 5)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 KiB             [####       ] /empty                                    "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn enter_subdirectory_restores_cursor() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Right, Key::Down, Key::Down, Key::Left, Key::Right];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 6)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project/src -----------------------------------------------------"
    "                          /..                                                   "
    "    8.0 KiB [###########]  main.rs                                              "
    "H   4.0 KiB [########   ]  linked                                               "
    "*Total disk usage:  16.0 KiB   Apparent size:   9.2 KiB   Items: 2              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn enter_parent_row() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Down, Key::Down, Key::Enter, Key::Enter];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 KiB             [####       ] /empty                                    "
    "    4.0 KiB             [####       ]  README.md                                "
    "H   4.0 KiB             [####       ]  also-linked                              "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn enter_without_directory() {
    let tree = tree_of(SOURCE, false);
    let screen = |keys: &[Key]| screen(&tree, root(&tree), &imported(), keys, (80, 18));
    let mut readme = vec![Key::Down; 3];
    assert_eq!(screen(&readme), {
        readme.push(Key::Enter);
        screen(&readme)
    });
    let mut mnt = vec![Key::Down; 11];
    assert_eq!(screen(&mnt), {
        mnt.push(Key::Enter);
        screen(&mnt)
    });
    assert_eq!(screen(&[]), screen(&[Key::Left]));
    for parent in [Key::Char('h'), Key::Char('<'), Key::Backspace] {
        assert_eq!(screen(&[]), screen(&[Key::Right, parent]));
    }
}

#[test]
fn enter_parent_cuts_path() {
    let tree = tree_of(
        br#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"/data/","asize":4096,"dsize":4096},
{"name":"big","asize":8192,"dsize":8192},
[{"name":"sub","asize":4096,"dsize":4096}]]]"#,
        false,
    );
    let keys = [Key::Down, Key::Right, Key::Left];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 5)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /data ----------------------------------------------------------------------"
    "    8.0 KiB [###########]  big                                                  "
    "e   4.0 KiB [########   ] /sub                                                  "
    "*Total disk usage:  16.0 KiB   Apparent size:  16.0 KiB   Items: 2              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_keeps_cursor() {
    let tree = tree_of(SOURCE, false);
    let mut keys = vec![Key::Down; 9];
    keys.push(Key::Char('n'));
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    ">   0.0   B             [           ] /mnt                                      "
    "<   0.0   B             [           ]  node_modules                             "
    "^   0.0   B             [           ] /proc                                     "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "    0.0   B             [           ]  raw \xFF\xFE                             "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_first_key() {
    let tree = tree_of(SOURCE, false);
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &[Key::Char('n')], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "    4.0 KiB             [####       ]  README.md                                "
    "H   4.0 KiB             [####       ]  also-linked                              "
    "    0.0   B             [           ]  broken                                   "
    "e   4.0 KiB             [####       ] /empty                                    "
    ">   0.0   B             [           ] /mnt                                      "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_name_toggle() {
    let tree = tree_of(NAMES.as_bytes(), false);
    let keys = [Key::Char('n'), Key::Char('n')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /names ---------------------------------------------------------------------"
    ">   0.0   B [           ] /zfs                                                  "
    "    4.0 KiB [###########]  file10                                               "
    "    4.0 KiB [###########]  file9                                                "
    "e   4.0 KiB [###########] /dir                                                  "
    "<   0.0   B [           ]  apattern                                             "
    "    4.0 KiB [###########]  File2                                                "
    "*Total disk usage:  16.0 KiB   Apparent size:  40.0   B   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_apparent_size_ascending() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Char('a'), Key::Char('s')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 10)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "    2.0   B             [           ]  raw \xFF\xFE                             "
    "H 300.0   B             [           ]  also-linked                              "
    "    1.2 KiB             [           ]  README.md                                "
    "e   4.0 KiB             [           ] /empty                                    "
    "!   4.0 KiB             [           ] /unreadable                               "
    "    9.2 KiB S 300.0   B [           ] /src                                      "
    "    1.0 MiB             [###########]  sparse                                   "
    " Total disk usage:  32.0 KiB  *Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    RRRRRRRRRRRRRRRRRRRRRRRRRRRR##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_item_count_ascending() {
    let tree = tree_of(
        item_counts(&[("few", 3), ("thousands", 1234), ("many", 12345)]).as_bytes(),
        false,
    );
    let keys = [Key::Char('c'), Key::Char('C'), Key::Char('C')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 7)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /items ---------------------------------------------------------------------"
    "    0.0   B [           ]         file                                          "
    "    0.0   B [           ]      3 /few                                           "
    "    0.0   B [           ]  1,234 /thousands                                     "
    "    0.0   B [           ] 12,345 /many                                          "
    "*Total disk usage:   0.0   B   Apparent size:   0.0   B   Items: 13,586         "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn sort_mtime_ascending() {
    let tree = tree_of(MTIME.as_bytes(), true);
    let options = BrowserOptions {
        extended: true,
        ..imported()
    };
    let keys = [Key::Char('m'), Key::Char('M'), Key::Char('M')];
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &keys, (80, 8))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /mtime ---------------------------------------------------------------------"
    "    4.0 KiB [########   ]                   no mtime  nomtime                   "
    "    4.0 KiB [########   ]  2024-01-03 HH:MM:SS +ZZZZ  early.txt                 "
    "    8.0 KiB [###########]  2024-01-04 HH:MM:SS +ZZZZ /old                       "
    "    4.0 KiB [########   ]  2024-01-06 HH:MM:SS +ZZZZ  latest.txt                "
    "    4.0 KiB [########   ]                   no mtime  plain                     "
    "*Total disk usage:  28.0 KiB   Apparent size:   8.5 KiB   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn mtime_keys_without_extended() {
    let tree = tree_of(MTIME.as_bytes(), false);
    let keys = [Key::Char('m'), Key::Char('M')];
    assert_eq!(
        screen(&tree, root(&tree), &imported(), &keys, (80, 8)),
        screen(&tree, root(&tree), &imported(), &[], (80, 8))
    );
}

#[test]
fn sort_directories_first_toggle() {
    let tree = tree_of(NAMES.as_bytes(), false);
    let keys = [Key::Char('n'), Key::Char('t')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /names ---------------------------------------------------------------------"
    "e   4.0 KiB [###########] /dir                                                  "
    ">   0.0   B [           ] /zfs                                                  "
    "    4.0 KiB [###########]  File2                                                "
    "<   0.0   B [           ]  apattern                                             "
    "    4.0 KiB [###########]  file9                                                "
    "    4.0 KiB [###########]  file10                                               "
    "*Total disk usage:  16.0 KiB   Apparent size:  40.0   B   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn hide_hidden_keeps_cursor() {
    let tree = tree_of(HIDDEN.as_bytes(), false);
    let keys = [Key::Down, Key::Down, Key::Char('e')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /data ----------------------------------------------------------------------"
    "   24.0 KiB [######     ] /photos                                               "
    "   10.0 KiB [##         ]  notes.txt                                            "
    "    4.0 KiB [#          ]  a-very-long-file-name.txt                            "
    "H   4.0 KiB [#          ]  settings-link                                        "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  98.0 KiB   Apparent size:  92.5 KiB   Items: 12             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn hide_hidden_cursor_entry() {
    let tree = tree_of(HIDDEN.as_bytes(), false);
    let keys = [Key::Down, Key::Down, Key::Down, Key::Char('e')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /data ----------------------------------------------------------------------"
    "   24.0 KiB [######     ] /photos                                               "
    "   10.0 KiB [##         ]  notes.txt                                            "
    "    4.0 KiB [#          ]  a-very-long-file-name.txt                            "
    "H   4.0 KiB [#          ]  settings-link                                        "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  98.0 KiB   Apparent size:  92.5 KiB   Items: 12             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn display_keys() {
    let tree = tree_of(SOURCE, false);
    let screen = |options: &BrowserOptions, keys: &[Key]| {
        screen(&tree, root(&tree), options, keys, (80, 18))
    };
    let graph = |show_graph, show_percent| BrowserOptions {
        show_graph,
        show_percent,
        ..imported()
    };
    assert_eq!(
        screen(&imported(), &[Key::Char('g')]),
        screen(&graph(false, true), &[])
    );
    assert_eq!(
        screen(&imported(), &[Key::Char('g'); 2]),
        screen(&graph(true, true), &[])
    );
    assert_eq!(
        screen(&imported(), &[Key::Char('g'); 3]),
        screen(&graph(false, false), &[])
    );
    assert_eq!(
        screen(&imported(), &[Key::Char('g'); 4]),
        screen(&imported(), &[])
    );
    let shared = |shared_column| BrowserOptions {
        shared_column,
        ..imported()
    };
    assert_eq!(
        screen(&imported(), &[Key::Char('u')]),
        screen(&shared(SharedColumn::Unique), &[])
    );
    assert_eq!(
        screen(&imported(), &[Key::Char('u'); 2]),
        screen(&shared(SharedColumn::Off), &[])
    );
    assert_eq!(
        screen(&imported(), &[Key::Char('u'); 3]),
        screen(&imported(), &[])
    );
    let item_count = BrowserOptions {
        show_item_count: true,
        ..imported()
    };
    assert_eq!(
        screen(&imported(), &[Key::Char('c')]),
        screen(&item_count, &[])
    );
    assert_eq!(
        screen(&imported(), &[Key::Char('a'); 2]),
        screen(&imported(), &[Key::Down; 5])
    );
}

#[test]
fn quit_confirmation() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        confirm_quit: true,
        ..imported()
    };
    let keys = [Key::Down, Key::Down, Key::Char('q')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 10)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####┌── Confirm quit ────┐                             "
    "e   4.0 KiB             [####│                    │                             "
    "    4.0 KiB             [####│ Really quit? (y/N) │                             "
    "H   4.0 KiB             [####└────────────────────┘                             "
    "    0.0   B             [           ]  sparse                                   "
    "    0.0   B             [           ]  raw \xFF\xFE                             "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................BBBBBBBBBBBBBB..................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRR......................RRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............................................B.B................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn quit_confirmation_cut_off() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        confirm_quit: true,
        ..imported()
    };
    let keys = [Key::Char('q')];
    // The window of 22 by 4 cells starts at the top left in both terminals, and the smaller one
    // cuts off its right column and its bottom row rather than drawing its frame on its edge.
    let (width, height) = (21, 3);
    let cells = |screen: String| {
        let lines: Vec<&str> = screen.lines().collect();
        let rows = lines.len() / 2;
        let text = lines[..height]
            .iter()
            .map(|line| line.chars().take(width + 1));
        let modifiers = lines[rows..rows + height]
            .iter()
            .map(|line| line.chars().take(width));
        text.chain(modifiers)
            .map(String::from_iter)
            .collect::<Vec<_>>()
    };
    let cut_off = cells(screen(&tree, root(&tree), &options, &keys, (21, 3)));
    assert_eq!(cut_off[0], "\"┌── Confirm quit ────");
    assert_eq!(
        cut_off,
        cells(screen(&tree, root(&tree), &options, &keys, (23, 5)))
    );
}

#[test]
fn quit_keys() {
    let tree = tree_of(SOURCE, false);
    let quits = |options: &BrowserOptions, keys: &[Key]| {
        let mut options = options.clone();
        let mut tree = tree.clone();
        let mut browser = Browser::new(&tree, root(&tree), &options, &mut |_| {});
        keys.iter()
            .map(|&key| {
                browser
                    .key_input(&mut tree, &mut options, key, 24, &mut |_| {})
                    .expect("key is handled")
                    == Action::Quit
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(quits(&imported(), &[Key::Char('q')]), [true]);
    let options = BrowserOptions {
        confirm_quit: true,
        ..imported()
    };
    let keys = [
        Key::Char('q'),
        Key::Char('q'),
        Key::Char('q'),
        Key::Char('n'),
        Key::Char('q'),
        Key::Char('y'),
        Key::Char('q'),
        Key::Char('Y'),
    ];
    assert_eq!(
        quits(&options, &keys),
        [false, false, false, false, false, true, false, true]
    );
    assert_eq!(
        screen(
            &tree,
            root(&tree),
            &options,
            &[Key::Char('q'), Key::Char('j')],
            (80, 10)
        ),
        screen(&tree, root(&tree), &options, &[], (80, 10))
    );
}

#[test]
fn refresh_disabled_imported() {
    let tree = tree_of(SOURCE, false);
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &[Key::Char('r')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Message ───────────────────────────────────────────────┐          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│ Refresh feature disabled.                                │          "
    "H   4.0 Ki│ Re-run with --enable-refresh to enable this option.      │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                Press any key to continue │          "
    "    0.0   └──────────────────────────────────────────────────────────┘rol \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn refresh() {
    let mut tree = tree_of(SOURCE, false);
    let mut options = BrowserOptions::default();
    let mut browser = Browser::new(&tree, root(&tree), &options, &mut |_| {});
    let mut action = |browser: &mut Browser, tree: &mut Tree, key| {
        browser
            .key_input(tree, &mut options, key, 12, &mut |_| {})
            .expect("key is handled")
    };
    assert_eq!(
        action(&mut browser, &mut tree, Key::Char('r')),
        Action::Refresh
    );
    assert_eq!(browser.directory(), root(&tree));
    assert_eq!(action(&mut browser, &mut tree, Key::Enter), Action::Browse);
    assert_eq!(
        action(&mut browser, &mut tree, Key::Char('r')),
        Action::Refresh
    );
    assert_eq!(browser.directory(), subdirectory(&tree, b"src"));
}

#[test]
fn refresh_disabled() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        can_refresh: false,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('r')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Message ───────────────────────────────────────────────┐          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│ Directory refresh feature disabled.                      │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │                                Press any key to continue │          "
    "    0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn shell_disabled() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        can_shell: false,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('b')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Message ───────────────────────────────────────────────┐          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│ Shell feature disabled.                                  │          "
    "H   4.0 Ki│ Re-run with --enable-shell to enable this option.        │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                Press any key to continue │          "
    "    0.0   └──────────────────────────────────────────────────────────┘rol \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn delete_disabled_imported() {
    let tree = tree_of(SOURCE, false);
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &[Key::Char('d')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Message ───────────────────────────────────────────────┐          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│ File deletion is disabled.                               │          "
    "H   4.0 Ki│ Re-run with --enable-delete to enable this option.       │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                Press any key to continue │          "
    "    0.0   └──────────────────────────────────────────────────────────┘rol \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn delete_disabled() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        can_delete: false,
        ..BrowserOptions::default()
    };
    let keys = [Key::Down, Key::Down, Key::Enter, Key::Char('d')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [readonly]"
    "--- /home/user/project/empty ---------------------------------------------------"
    "                          /..                                                   "
    "          ┌── Message ───────────────────────────────────────────────┐          "
    "          │                                                          │          "
    "          │ File deletion is disabled.                               │          "
    "          │                                                          │          "
    "          │                                Press any key to continue │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:   4.0 KiB   Apparent size:   4.0 KiB   Items: 0              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    let empty = tree_of(
        br#"[1,2,{"progname":"ncdu","progver":"2.9.2"},[{"name":"/empty"}]]"#,
        false,
    );
    assert_eq!(
        screen(&empty, root(&empty), &options, &[Key::Char('d')], (80, 12)),
        screen(&empty, root(&empty), &options, &[], (80, 12))
    );
}

const DELETE: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"[DIR]","asize":4096,"dsize":4096},
{"name":"a.txt","asize":1000,"dsize":4096},
{"name":"b.txt","asize":2000,"dsize":8192},
{"name":"c.txt","asize":3000,"dsize":12288},
[{"name":"top","asize":4096,"dsize":4096},
[{"name":"dir","asize":4096,"dsize":4096},
{"name":"f","asize":5000,"dsize":8192},
[{"name":"deep","asize":4096,"dsize":4096},{"name":"g","asize":6000,"dsize":8192}]],
{"name":"keep","asize":100,"dsize":4096}]]]"#;

const DELETE_FILES: [&str; 6] = [
    "a.txt",
    "b.txt",
    "c.txt",
    "top/dir/f",
    "top/dir/deep/g",
    "top/keep",
];

fn on_disk(export: &str, files: &[&str]) -> (TempDir, Tree) {
    let directory = TempDir::new().expect("temporary directory is created");
    for file in files {
        let path = directory.path().join(file);
        fs::create_dir_all(path.parent().expect("file is in a directory"))
            .expect("directory is created");
        fs::write(&path, b"").expect("file is written");
    }
    let root = directory.path().to_str().expect("path is UTF-8");
    let tree = tree_of(export.replace("[DIR]", root).as_bytes(), false);
    (directory, tree)
}

fn redact_directory(screen: &str, directory: &TempDir) -> String {
    let path = directory.path().to_str().expect("path is UTF-8");
    let fill = "-".repeat(path.chars().count() - "[DIR]".len());
    let mut redacted = String::new();
    for line in screen.lines() {
        if let Some(start) = line.strip_suffix('"')
            && start.contains(path)
        {
            let _ = writeln!(redacted, "{}{fill}\"", start.replacen(path, "[DIR]", 1));
        } else {
            let _ = writeln!(redacted, "{line}");
        }
    }
    redacted
}

struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(path: PathBuf) -> Self {
        fs::set_permissions(&path, Permissions::from_mode(0o555)).expect("directory is read-only");
        Self(path)
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, Permissions::from_mode(0o755));
    }
}

#[test]
fn delete_confirmation() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions::default();
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('d')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Confirm delete ────────────────────────────────────────┐          "
    "e   4.0 Ki│ Are you sure you want to delete "src"                    │          "
    "    4.0 Ki│                 and all of its contents?                 │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │              yes       no    don't ask me again          │          "
    "    0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBBBBBBBBB...................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ...................................RR...........................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn delete_confirmation_keys() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions::default();
    let keys = [
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Char('d'),
        Key::Right,
        Key::Char('h'),
        Key::Left,
    ];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Confirm delete ────────────────────────────────────────┐          "
    "e   4.0 Ki│ Are you sure you want to delete "README.md"?             │          "
    "    4.0 Ki│                                                          │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │              yes       no    don't ask me again          │          "
    "    0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBBBBBBB...................................................
    ................................................................................
    RRRRRRRRRR............................................................RRRRRRRRRR
    ................................................................................
    .........................RRR....................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn delete_cancel() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let options = BrowserOptions::default();
    let before = screen(&tree, root(&tree), &options, &[], (80, 12));
    let cases: [&[Key]; 4] = [
        &[Key::Char('d'), Key::Enter],
        &[Key::Char('d'), Key::Char('q')],
        &[Key::Char('d'), Key::Left, Key::Char('l'), Key::Enter],
        &[Key::Char('d'), Key::Left, Key::Char('q')],
    ];
    for keys in cases {
        assert_eq!(
            screen(&tree, root(&tree), &options, keys, (80, 12)),
            before,
            "{keys:?}"
        );
    }
    for file in DELETE_FILES {
        assert!(directory.path().join(file).exists(), "{file}");
    }
}

#[test]
fn delete_file() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let keys = [Key::Down, Key::Down, Key::Char('d'), Key::Left, Key::Enter];
    let screen = screen(
        &tree,
        root(&tree),
        &BrowserOptions::default(),
        &keys,
        (80, 12),
    );
    assert_snapshot!(redact_directory(&screen, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR] ----------------------------------------------------------------------"
    "   32.0 KiB [###########] /top                                                  "
    "   12.0 KiB [####       ]  c.txt                                                "
    "    4.0 KiB [#          ]  a.txt                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  52.0 KiB   Apparent size:  30.7 KiB   Items: 8              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    assert!(!directory.path().join("b.txt").exists());
}

#[test]
fn delete_directory() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let keys = [
        Key::Enter,
        Key::Down,
        Key::Char('d'),
        Key::Left,
        Key::Enter,
        Key::Left,
    ];
    let screen = screen(
        &tree,
        root(&tree),
        &BrowserOptions::default(),
        &keys,
        (80, 12),
    );
    assert_snapshot!(redact_directory(&screen, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR] ----------------------------------------------------------------------"
    "   12.0 KiB [###########]  c.txt                                                "
    "    8.0 KiB [########   ] /top                                                  "
    "    8.0 KiB [########   ]  b.txt                                                "
    "    4.0 KiB [####       ]  a.txt                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  36.0 KiB   Apparent size:  14.0 KiB   Items: 5              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    assert!(!directory.path().join("top/dir").exists());
    assert!(directory.path().join("top/keep").exists());
}

#[test]
fn delete_cursor() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let keys = [
        Key::Enter,
        Key::End,
        Key::Char('d'),
        Key::Left,
        Key::Enter,
        Key::Char('d'),
        Key::Left,
        Key::Enter,
    ];
    let screen = screen(
        &tree,
        root(&tree),
        &BrowserOptions::default(),
        &keys,
        (80, 12),
    );
    assert_snapshot!(redact_directory(&screen, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR]/top ------------------------------------------------------------------"
    "                          /..                                                   "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:   4.0 KiB   Apparent size:   4.0 KiB   Items: 0              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    assert!(!directory.path().join("top/keep").exists());
    assert!(!directory.path().join("top/dir").exists());
}

#[test]
fn delete_without_confirmation() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let keys = [
        Key::Down,
        Key::Char('d'),
        Key::Right,
        Key::Enter,
        Key::Char('d'),
    ];
    let rendered = screen(
        &tree,
        root(&tree),
        &BrowserOptions::default(),
        &keys,
        (80, 12),
    );
    assert_snapshot!(redact_directory(&rendered, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR] ----------------------------------------------------------------------"
    "   32.0 KiB [###########] /top                                                  "
    "    4.0 KiB [#          ]  a.txt                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  40.0 KiB   Apparent size:  27.8 KiB   Items: 7              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    assert!(!directory.path().join("c.txt").exists());
    assert!(!directory.path().join("b.txt").exists());

    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let options = BrowserOptions {
        confirm_delete: false,
        ..BrowserOptions::default()
    };
    screen(&tree, root(&tree), &options, &[Key::Char('d')], (80, 12));
    assert!(!directory.path().join("top").exists());
}

#[test]
fn delete_hard_link() {
    let export = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"[DIR]","asize":4096,"dsize":4096},
{"name":"x","asize":100,"dsize":4096,"ino":5,"hlnkc":true,"nlink":2},
[{"name":"sub","asize":4096,"dsize":4096},
{"name":"y","asize":100,"dsize":4096,"ino":5,"hlnkc":true,"nlink":2}]]]"#;
    let (directory, tree) = on_disk(export, &["x", "sub/y"]);
    let keys = [Key::Down, Key::Char('d'), Key::Left, Key::Enter];
    let screen = screen(
        &tree,
        root(&tree),
        &BrowserOptions::default(),
        &keys,
        (80, 12),
    );
    assert_snapshot!(redact_directory(&screen, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR] ----------------------------------------------------------------------"
    "    8.0 KiB S   4.0 KiB [###########] /sub                                      "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:   8.0 KiB   Apparent size:   8.0 KiB   Items: 2              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    assert!(!directory.path().join("x").exists());
}

const READ_ONLY: &str = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"[DIR]","asize":4096,"dsize":4096},
[{"name":"ro","asize":4096,"dsize":4096},
{"name":"a","asize":10,"dsize":4096},
{"name":"b","asize":10,"dsize":4096}]]]"#;

#[test]
fn delete_error() {
    let (directory, tree) = on_disk(READ_ONLY, &["ro/a", "ro/b"]);
    let _read_only = ReadOnly::new(directory.path().join("ro"));
    let keys = [Key::Char('d'), Key::Left, Key::Enter];
    let screen = screen(
        &tree,
        root(&tree),
        &BrowserOptions::default(),
        &keys,
        (80, 12),
    );
    assert_snapshot!(screen, @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ┌── Error ─────────────────────────────────────────────────┐          "
    "          │ Error deleting ro/b                                      │          "
    "          │   Access denied                                          │          "
    "          │                                                          │          "
    "          │             abort    ignore    ignore all                │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBB............................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ........................RRRRR...................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    "#);
}

#[test]
fn delete_error_options() {
    let (directory, tree) = on_disk(READ_ONLY, &["ro/a", "ro/b"]);
    let _read_only = ReadOnly::new(directory.path().join("ro"));
    let options = BrowserOptions::default();
    let before = screen(&tree, root(&tree), &options, &[], (80, 12));
    let confirm = [Key::Char('d'), Key::Left, Key::Enter];
    let cases: [&[Key]; 3] = [
        &[Key::Enter],
        &[Key::Char('q')],
        &[
            Key::Right,
            Key::Right,
            Key::Enter,
            Key::Char('d'),
            Key::Left,
            Key::Enter,
        ],
    ];
    for keys in cases {
        let keys = [&confirm[..], keys].concat();
        assert_eq!(
            screen(&tree, root(&tree), &options, &keys, (80, 12)),
            before,
            "{keys:?}"
        );
    }
    let keys = [&confirm[..], &[Key::Char('l'), Key::Enter]].concat();
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 12)), @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ┌── Error ─────────────────────────────────────────────────┐          "
    "          │ Error deleting ro/a                                      │          "
    "          │   Access denied                                          │          "
    "          │                                                          │          "
    "          │             abort    ignore    ignore all                │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBB............................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .................................RRRRRR.........................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    "#);
    assert!(directory.path().join("ro/a").exists());
    assert!(directory.path().join("ro/b").exists());
}

#[test]
fn delete_error_not_empty() {
    let export = r#"[1,2,{"progname":"ncdu","progver":"2.9.2"},
[{"name":"[DIR]","asize":4096,"dsize":4096},
[{"name":"full","asize":4096,"dsize":4096}]]]"#;
    let (directory, tree) = on_disk(export, &["full/unknown"]);
    let keys = [Key::Char('d'), Key::Left, Key::Enter];
    let screen = screen(
        &tree,
        root(&tree),
        &BrowserOptions::default(),
        &keys,
        (80, 12),
    );
    assert_snapshot!(screen, @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ┌── Error ─────────────────────────────────────────────────┐          "
    "          │ Error deleting full/full                                 │          "
    "          │   Directory not empty                                    │          "
    "          │                                                          │          "
    "          │             abort    ignore    ignore all                │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBB............................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ........................RRRRR...................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    "#);
    assert!(directory.path().join("full/unknown").exists());
}

#[test]
fn delete_progress() {
    let (directory, mut tree) = on_disk(DELETE, &DELETE_FILES);
    let mut options = BrowserOptions {
        confirm_delete: false,
        ..BrowserOptions::default()
    };
    let mut browser = Browser::new(&tree, root(&tree), &options, &mut |_| {});
    let action = browser
        .key_input(&mut tree, &mut options, Key::Char('d'), 12, &mut |_| {})
        .expect("key is handled");
    assert_eq!(action, Action::Delete);
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).expect("terminal opens");
    let mut drawn = false;
    browser.delete(&mut tree, &mut |deletion, tree, _| {
        if !drawn {
            terminal
                .draw(|frame| deletion.draw(frame, tree, &options))
                .expect("deletion draws");
            drawn = true;
        }
    });
    assert_snapshot!(render(&terminal), @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ┌── Deleting... ───────────────────────────────────────────┐          "
    "          │                                                          │          "
    "          │ /top                                                     │          "
    "          │                                                          │          "
    "          │                                        Press q to abort  │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBBBB......................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .........................................................B......................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    "#);
    assert!(!directory.path().join("top").exists());
}

#[test]
fn delete_command_confirmation() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        delete_command: b"trash-put --verbose --trash-dir=/tmp/trash".to_vec(),
        ..BrowserOptions::default()
    };
    let mut keys = [Key::Down; 8];
    keys[7] = Key::Char('d');
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Confirm delete ────────────────────────────────────────┐          "
    "e   4.0 Ki│ Are you sure you want to run "trash-put -...=/tmp/trash" │          "
    "    4.0 Ki│   on "quote " backslash \ tab \x09 control \x01 é"       │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │              yes       no    don't ask me again          │          "
    "    0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBBBBBBB...................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ...................................RR...........................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn delete_command_removed() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let options = BrowserOptions {
        delete_command: b"true".to_vec(),
        ..BrowserOptions::default()
    };
    let keys = [Key::Down, Key::Down, Key::Char('d'), Key::Left, Key::Enter];
    let screen = command_screen(&tree, &options, &keys, None);
    assert_snapshot!(redact_directory(&screen, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR] ----------------------------------------------------------------------"
    "   32.0 KiB [###########] /top                                                  "
    "   12.0 KiB [####       ]  c.txt                                                "
    "    4.0 KiB [#          ]  a.txt                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  52.0 KiB   Apparent size:  30.7 KiB   Items: 8              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    assert!(directory.path().join("b.txt").exists());
}

#[test]
fn delete_command_changed() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let options = BrowserOptions {
        delete_command: b"true".to_vec(),
        confirm_delete: false,
        ..BrowserOptions::default()
    };
    let stat = Stat {
        entry_type: EntryType::Regular,
        blocks: 40,
        size: 20_000,
        ..Stat::default()
    };
    let keys = [Key::Down, Key::Down, Key::Char('d')];
    let screen = command_screen(&tree, &options, &keys, Some(stat));
    assert_snapshot!(redact_directory(&screen, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR] ----------------------------------------------------------------------"
    "   32.0 KiB [###########] /top                                                  "
    "   20.0 KiB [########   ]  b.txt                                                "
    "   12.0 KiB [####       ]  c.txt                                                "
    "    4.0 KiB [#          ]  a.txt                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  72.0 KiB   Apparent size:  50.3 KiB   Items: 9              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn delete_command_hard_link() {
    let (directory, tree) = on_disk(DELETE, &DELETE_FILES);
    let options = BrowserOptions {
        delete_command: b"true".to_vec(),
        confirm_delete: false,
        ..BrowserOptions::default()
    };
    let stat = Stat {
        entry_type: EntryType::HardLink,
        blocks: 16,
        size: 5000,
        inode: 7,
        link_count: 2,
        ..Stat::default()
    };
    let keys = [Key::Down, Key::Down, Key::Char('d')];
    let screen = command_screen(&tree, &options, &keys, Some(stat));
    assert_snapshot!(redact_directory(&screen, &directory), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "--- [DIR] ----------------------------------------------------------------------"
    "   32.0 KiB [###########] /top                                                  "
    "   12.0 KiB [####       ]  c.txt                                                "
    "H   8.0 KiB [###        ]  b.txt                                                "
    "    4.0 KiB [#          ]  a.txt                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  60.0 KiB   Apparent size:  35.6 KiB   Items: 9              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_file() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Down, Key::Down, Key::Down, Key::Char('i')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 14)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Item info ─────────────────────────────────────────────┐          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│  Name: README.md                                         │          "
    "H   4.0 Ki│  Type: File                                              │          "
    "    0.0   │     Disk usage:   4.0 KiB (4,096)                        │          "
    "    0.0   │  Apparent size:   1.2 KiB (1,234)                        │          "
    "    0.0   │                                                          │rol \x01 é"
    "@   0.0   │                             Press i to close this window │          "
    "^   0.0   └──────────────────────────────────────────────────────────┘          "
    "<   0.0   B             [           ]  node_modules                             "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBB........................................................
    ................................................................................
    RRRRRRRRRR...BBBBBB...................................................RRRRRRRRRR
    .............BBBBBB.............................................................
    .............BBBBBBBBBBBBBBB....................................................
    .............BBBBBBBBBBBBBBB....................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_directory() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Char('i')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 Ki┌── Item info ─────────────────────────────────────────────┐          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│  Name: src                                               │          "
    "    4.0 Ki│  Type: Directory                                         │          "
    "H   4.0 Ki│     Disk usage:  16.0 KiB (16,384)                       │          "
    "    0.0   │       > shared:   4.0 KiB (4,096)                        │          "
    "    0.0   │       > unique:  12.0 KiB (12,288)                       │          "
    "    0.0   │  Apparent size:   9.2 KiB (9,396)                        │rol \x01 é"
    "@   0.0   │       > shared: 300.0   B (300)                          │          "
    "^   0.0   │       > unique:   8.9 KiB (9,096)                        │          "
    "<   0.0   │      Sub items: 2                                        │          "
    ">   0.0   │                                                          │          "
    "    0.0   │                             Press i to close this window │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "                                                                                "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRR...BBBBBBBBBBB..............................................RRRRRRRRRR
    ................................................................................
    .............BBBBBB.............................................................
    .............BBBBBB.............................................................
    .............BBBBBBBBBBBBBBB....................................................
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBBBBBB....................................................
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBBBBBB....................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_extended_hard_link() {
    let tree = tree_of(SOURCE, true);
    let options = BrowserOptions {
        si: true,
        extended: true,
        ..imported()
    };
    let keys = [Key::Down, Key::Down, Key::Down, Key::Down, Key::Char('i')];
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &keys, (80, 16))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.4 kB S   4.1 kB [###########] /src                                        "
    "!   4.1 kB┌── Item info ───────────────────────────1:Info───2:Links──┐          "
    "e   4.1 kB│                                                          │          "
    "    4.1 kB│  Name: also-linked                                       │          "
    "H   4.1 kB│  Mode: -rw-r--r--  UID: 1000   GID: 1000                 │          "
    "    0.0  B│  Last modified: 2023-11-14 HH:MM:SS +ZZZZ                │          "
    "    0.0  B│     Disk usage:   4.1 kB (4,096)                         │          "
    "    0.0  B│  Apparent size: 300.0  B (300)                           │rol \x01 é"
    "@   0.0  B│     Link count: 2      Inode: 104                        │          "
    "^   0.0  B│                                                          │          "
    "<   0.0  B│                             Press i to close this window │          "
    ">   0.0  B└──────────────────────────────────────────────────────────┘          "
    "    0.0  B            [           ]  broken                                     "
    "*Total disk usage:  32.8 kB   Apparent size:   1.1 MB   Items: 15               "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBB...........................#RRRRR...B...................
    ................................................................................
    .............BBBBBB.............................................................
    RRRRRRRRRR...BBBBBB..........BBBBBBB......BBBBBB......................RRRRRRRRRR
    .............BBBBBBBBBBBBBBB....................................................
    .............BBBBBBBBBBBBBBB....................................................
    .............BBBBBBBBBBBBBBB....................................................
    .............BBBBBBBBBBBBBBB.....BBBBBBBBB......................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_extended_without_mtime() {
    let tree = tree_of(MTIME.as_bytes(), true);
    let options = BrowserOptions {
        extended: true,
        ..imported()
    };
    let keys = [Key::End, Key::Up, Key::Up, Key::Char('i')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 14)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /mtime ---------------------------------------------------------------------"
    "    8.0 Ki┌── Item info ─────────────────────────────────────────────┐          "
    "    4.0 Ki│                                                          │          "
    "    4.0 Ki│  Name: nomtime                                           │          "
    "    4.0 Ki│    UID: 1000                                             │          "
    "    4.0 Ki│     Disk usage:   4.0 KiB (4,096)                        │          "
    "          │  Apparent size: 100.0   B (100)                          │          "
    "          │                                                          │          "
    "          │                                                          │          "
    "          │                             Press i to close this window │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "                                                                                "
    "*Total disk usage:  28.0 KiB   Apparent size:   8.5 KiB   Items: 6              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    .............BBBBBBBBBBB........................................................
    ................................................................................
    RRRRRRRRRR...BBBBBB...................................................RRRRRRRRRR
    .............BBBBBBB............................................................
    .............BBBBBBBBBBBBBBB....................................................
    .............BBBBBBBBBBBBBBB....................................................
    ................................................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_read_error() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::End, Key::Char('i')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 14)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "e   4.0 KiB             [####       ] /empty                                    "
    "    4.0 Ki┌── Item info ─────────────────────────────────────────────┐          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │  Name: broken                                            │          "
    "    0.0   │  Type: Excluded                                          │          "
    "    0.0   │     Disk usage:   0.0   B (0)                            │rol \x01 é"
    "@   0.0   │  Apparent size:   0.0   B (0)                            │          "
    "^   0.0   │                                                          │          "
    "<   0.0   │                             Press i to close this window │          "
    ">   0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  broken                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBB........................................................
    ................................................................................
    .............BBBBBB.............................................................
    .............BBBBBB.............................................................
    .............BBBBBBBBBBBBBBB....................................................
    .............BBBBBBBBBBBBBBB....................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_links() {
    let tree = tree_of(SOURCE, false);
    let keys = [
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Char('i'),
        Key::Char('2'),
        Key::Down,
    ];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 16)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 Ki┌── Item info ───────────────────────────1:Info───2:Links──┐          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│ */also-linked                                            │          "
    "    4.0 Ki│  src/linked                                              │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │rol \x01 é"
    "@   0.0   │                                                          │          "
    "^   0.0   │                                                          │          "
    "<   0.0   │                                                          │          "
    ">   0.0   │     2/2                     Press i to close this window │          "
    "    0.0   └──────────────────────────────────────────────────────────┘          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    .............BBBBBBBBBBB...........................B........#RRRRRR.............
    ................................................................................
    ................................................................................
    ............RRRRRRRRRRR.........................................................
    RRRRRRRRRR............................................................RRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_links_scroll() {
    let tree = tree_of(LINKS.as_bytes(), false);
    let keys = [
        Key::Down,
        Key::Char('i'),
        Key::Char('2'),
        Key::PageDown,
        Key::PageUp,
    ];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 16)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /links ---------------------------------------------------------------------"
    "    8.0 Ki┌── Item info ───────────────────────────1:Info───2:Links──┐          "
    "H   4.0 Ki│                                                          │          "
    "H   4.0 Ki│  /c                                                      │          "
    "H   4.0 Ki│  /d                                                      │          "
    "H   4.0 Ki│  /e                                                      │          "
    "H   4.0 Ki│  /f                                                      │          "
    "H   4.0 Ki│  /g                                                      │          "
    "H   4.0 Ki│ */h                                                      │          "
    "H   4.0 Ki│  sub/a-file-name-that-is-lo...be-shortened-in-the-window │          "
    "          │  sub/x                                                   │          "
    "          │  sub/y                                                   │          "
    "          │     6/11                    Press i to close this window │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "*Total disk usage:  12.0 KiB   Apparent size:   8.1 KiB   Items: 12             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    .............BBBBBBBBBBB...........................B........#RRRRRR.............
    RRRRRRRRRR............................................................RRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ............RRR.................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_links_enter() {
    let tree = tree_of(SOURCE, false);
    let keys = [
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Char('i'),
        Key::Char('2'),
        Key::Down,
        Key::Enter,
        Key::Char('h'),
    ];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 6)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "H   4.0 KiB [########   ]  linked                                               "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  16.0 KiB   Apparent size:   9.2 KiB   Items: 2              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn info_keys() {
    let tree = tree_of(SOURCE, false);
    let src = subdirectory(&tree, b"src");
    let screen_of = |directory: DirectoryId, keys: &[Key]| {
        screen(&tree, directory, &imported(), keys, (80, 18))
    };
    let root = root(&tree);
    let (i, j, k) = (Key::Char('i'), Key::Down, Key::Up);
    let link = [j, j, j, j];

    assert_ne!(screen_of(root, &[i]), screen_of(root, &[]));
    assert_eq!(screen_of(root, &[i, i]), screen_of(root, &[]));
    assert_eq!(screen_of(root, &[i, Key::Char('q')]), screen_of(root, &[]));
    let mut options = imported();
    let mut tree = tree.clone();
    let mut browser = Browser::new(&tree, root, &options, &mut |_| {});
    let mut key_input = |key| {
        browser
            .key_input(&mut tree, &mut options, key, 18, &mut |_| {})
            .expect("key is handled")
            == Action::Quit
    };
    key_input(i);
    assert!(!key_input(Key::Char('q')));
    assert_eq!(screen_of(root, &[i, j, j]), screen_of(root, &[j, j, i]));
    assert_eq!(
        screen_of(root, &[i, Key::End]),
        screen_of(root, &[Key::End, i])
    );
    assert_eq!(screen_of(src, &[j, i, k]), screen_of(src, &[j, k]));
    assert_eq!(screen_of(src, &[i]), screen_of(src, &[]));
    assert_eq!(
        screen_of(root, &[j, i, Key::Char('n'), Key::Char('g')]),
        screen_of(root, &[j, Key::Char('n'), Key::Char('g'), i])
    );
    assert_eq!(
        screen_of(root, &[i, Key::Enter]),
        screen_of(root, &[Key::Enter])
    );
    assert_eq!(
        screen_of(src, &[j, i, Key::Char('<')]),
        screen_of(src, &[j, Key::Char('<')])
    );
    assert_eq!(
        screen_of(root, &[i, Key::Char('e')]),
        screen_of(root, &[Key::Char('e')])
    );
    assert_eq!(screen_of(root, &[i, Key::Char('h')]), screen_of(root, &[i]));
    assert_eq!(screen_of(root, &[i, Key::Char('2')]), screen_of(root, &[i]));
    let tab = |keys: &[Key]| screen_of(root, &[&link[..], &[i], keys].concat());
    assert_eq!(tab(&[Key::Char('l')]), tab(&[Key::Char('2')]));
    assert_eq!(tab(&[Key::Right]), tab(&[Key::Char('2')]));
    assert_eq!(tab(&[Key::Char('2'), Key::Char('1')]), tab(&[]));
    assert_eq!(tab(&[Key::Char('2'), Key::Char('h')]), tab(&[]));
    assert_eq!(tab(&[Key::Char('2'), Key::Left]), tab(&[]));
    assert_eq!(tab(&[Key::Char('2'), j, Key::Char('1')]), tab(&[]));
    assert_eq!(
        tab(&[Key::Char('2'), Key::End]),
        tab(&[Key::Char('2'), j, j])
    );
    assert_eq!(
        tab(&[Key::Char('2'), j, Key::Char('e'), i, Key::Char('2')]),
        screen_of(
            root,
            &[&link[..], &[Key::Char('e'), i, Key::Char('2'), j]].concat()
        )
    );
    assert_eq!(
        tab(&[Key::Char('2'), j, Key::Char('1'), k, j, Key::Char('2')]),
        tab(&[Key::Char('2')])
    );
}

#[test]
fn help() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Char('?')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 Ki┌── ncdu help ────────────────1:Keys───2:Format───3:About──┐          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│       up, k Move cursor up                               │          "
    "    4.0 Ki│     down, j Move cursor down                             │          "
    "H   4.0 Ki│ right/enter Open selected directory                      │          "
    "    0.0   │  left, <, h Open parent directory                        │          "
    "    0.0   │           n Sort by name (ascending/descending)          │          "
    "    0.0   │           s Sort by size (ascending/descending)          │rol \x01 é"
    "@   0.0   │           C Sort by items (ascending/descending)         │          "
    "^   0.0   │           M Sort by mtime (-e flag)                      │          "
    "<   0.0   │           d Delete selected file or directory            │          "
    ">   0.0   │           t Toggle dirs before files when sorting        │          "
    "    0.0   │                        -- more --                        │          "
    "          │                                         Press q to close │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRR...BBBBBBBBBBB................#RRRRR...B..........B.........RRRRRRRRRR
    ................................................................................
    ..................BBBBB.........................................................
    ................BBBBBBB.........................................................
    ............BBBBBBBBBBB.........................................................
    .............BBBBBBBBBB.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn help_scroll() {
    let tree = tree_of(SOURCE, false);
    let keys = [&[Key::Char('?')], &[Key::Char('j'); 11][..]].concat();
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 Ki┌── ncdu help ────────────────1:Keys───2:Format───3:About──┐          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│           g Show percentage and/or graph                 │          "
    "    4.0 Ki│           u Show/hide hard link shared sizes             │          "
    "H   4.0 Ki│           a Toggle between apparent size and disk usage  │          "
    "    0.0   │           c Toggle display of child item counts          │          "
    "    0.0   │           m Toggle display of latest mtime (-e flag)     │          "
    "    0.0   │           e Show/hide hidden or excluded files           │rol \x01 é"
    "@   0.0   │           i Show information about selected item         │          "
    "^   0.0   │           r Recalculate the current directory            │          "
    "<   0.0   │           b Spawn shell in current directory             │          "
    ">   0.0   │           q Quit ncdu                                    │          "
    "    0.0   │                                                          │          "
    "          │                                         Press q to close │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRR...BBBBBBBBBBB................#RRRRR...B..........B.........RRRRRRRRRR
    ................................................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn help_format() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Char('?'), Key::Char('2')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 Ki┌── ncdu help ────────────────1:Keys───2:Format───3:About──┐          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│  X  [size] [graph] [file or directory]                   │          "
    "    4.0 Ki│   The X is only present in the following cases:          │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │   ! An error occurred while reading this directory       │          "
    "    0.0   │   . An error occurred while reading a subdirectory       │          "
    "    0.0   │   < File or directory is excluded from the statistics    │rol \x01 é"
    "@   0.0   │   e Empty directory                                      │          "
    "^   0.0   │   > Directory was on another filesystem                  │          "
    "<   0.0   │   @ This is not a file nor a dir (symlink, socket, ...)  │          "
    ">   0.0   │   ^ Excluded Linux pseudo-filesystem                     │          "
    "    0.0   │   H Same file was already counted (hard link)            │          "
    "          │                                         Press q to close │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRR...BBBBBBBBBBB................B........#RRRRRRR...B.........RRRRRRRRRR
    ................................................................................
    .............BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB..............................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn help_about() {
    let tree = tree_of(SOURCE, false);
    let keys = [Key::Char('?'), Key::Char('3')];
    assert_snapshot!(screen(&tree, root(&tree), &imported(), &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 Ki┌── ncdu help ────────────────1:Keys───2:Format───3:About──┐          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│                                          NCurses         │          "
    "H   4.0 Ki│                                          Disk            │          "
    "    0.0   │                                          Usage           │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                          [VERSION]           │rol \x01 é"
    "@   0.0   │                                                          │          "
    "^   0.0   │          Written by Yorhel <projects@yorhel.nl>          │          "
    "<   0.0   │               https://dev.yorhel.nl/ncdu                 │          "
    ">   0.0   │                                                          │          "
    "    0.0   │                                                          │          "
    "          │                                         Press q to close │          "
    "          └──────────────────────────────────────────────────────────┘          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRR...BBBBBBBBBBB................B........B..........#RRRRRR...RRRRRRRRRR
    ................................................................................
    ................................................................................
    ......................RRRRRR..RRRRR......RR..RR..R..............................
    ......................RR..RR..RR.........RR..RR..R..............................
    ......................RR..RR..RR.....RRRRRR..RR..R..............................
    ......................RR..RR..RR.....RR..RR..RR..R..............................
    ......................RR..RR..RRRRR..RRRRRR..RRRRR..............................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn help_keys() {
    let tree = tree_of(SOURCE, false);
    let screen_of = |keys: &[Key]| screen(&tree, root(&tree), &imported(), keys, (80, 18));
    let (help, i, j, k) = (Key::Char('?'), Key::Char('i'), Key::Down, Key::Up);
    let tab = |key: char| [help, Key::Char(key)];

    assert_ne!(screen_of(&[help]), screen_of(&[]));
    for key in [
        Key::Char('q'),
        help,
        i,
        Key::Enter,
        Key::Backspace,
        Key::Home,
        Key::End,
        Key::Other,
    ] {
        assert_eq!(screen_of(&[help, key]), screen_of(&[]), "{key:?}");
    }
    let mut options = imported();
    let mut tree = tree.clone();
    let mut browser = Browser::new(&tree, root(&tree), &options, &mut |_| {});
    let mut key_input = |key| {
        browser
            .key_input(&mut tree, &mut options, key, 18, &mut |_| {})
            .expect("key is handled")
            == Action::Quit
    };
    key_input(help);
    assert!(!key_input(Key::Char('q')));
    let confirm = BrowserOptions {
        confirm_quit: true,
        ..imported()
    };
    assert_eq!(
        screen(
            &tree,
            root(&tree),
            &confirm,
            &[help, Key::Char('q')],
            (80, 18)
        ),
        screen_of(&[])
    );
    assert_ne!(screen_of(&tab('2')), screen_of(&[help]));
    assert_ne!(screen_of(&tab('3')), screen_of(&tab('2')));
    assert_eq!(
        screen_of(&[&tab('3')[..], &[Key::Char('1')]].concat()),
        screen_of(&[help])
    );
    assert_eq!(screen_of(&[help, Key::Char('l')]), screen_of(&tab('2')));
    assert_eq!(
        screen_of(&[help, Key::Right, Key::Right]),
        screen_of(&tab('3'))
    );
    assert_eq!(
        screen_of(&[help, Key::Char('l'), Key::Char('l'), Key::Char('l')]),
        screen_of(&tab('3'))
    );
    assert_eq!(
        screen_of(&[&tab('3')[..], &[Key::Char('h')]].concat()),
        screen_of(&tab('2'))
    );
    assert_eq!(
        screen_of(&[&tab('3')[..], &[Key::Left, Key::Left]].concat()),
        screen_of(&[help])
    );
    assert_eq!(screen_of(&[help, Key::Char('h')]), screen_of(&[help]));
    let scrolled = screen_of(&[help, j]);
    assert_ne!(scrolled, screen_of(&[help]));
    assert_eq!(screen_of(&[help, Key::Char('j')]), scrolled);
    assert_eq!(screen_of(&[help, Key::Char(' ')]), scrolled);
    assert_eq!(screen_of(&[help, Key::PageDown]), scrolled);
    assert_eq!(screen_of(&[help, j, j, Key::Char('k')]), scrolled);
    assert_eq!(screen_of(&[help, j, j, k]), scrolled);
    assert_eq!(screen_of(&[help, j, j, Key::PageUp]), scrolled);
    assert_eq!(screen_of(&[help, k]), screen_of(&[help]));
    assert_eq!(
        screen_of(&[&tab('2')[..], &[j]].concat()),
        screen_of(&tab('2'))
    );
    assert_eq!(
        screen_of(&[&tab('3')[..], &[j, k]].concat()),
        screen_of(&tab('3'))
    );
    assert_eq!(screen_of(&[help, j, Key::Char('1')]), scrolled);
    assert_eq!(screen_of(&[help, j, Key::Char('h')]), scrolled);
    assert_eq!(screen_of(&[help, j, Key::Left]), scrolled);
    assert_eq!(
        screen_of(&[help, j, Key::Char('2'), Key::Char('1')]),
        screen_of(&[help])
    );
    assert_eq!(
        screen_of(&[help, j, Key::Char('q'), help]),
        screen_of(&[help])
    );
    assert_eq!(
        screen_of(&[&tab('2')[..], &[Key::Char('q'), help]].concat()),
        screen_of(&tab('2'))
    );
    assert_eq!(screen_of(&[i, help]), screen_of(&[help]));
    assert_eq!(screen_of(&[i, help, Key::Char('q')]), screen_of(&[]));
    let link = [j, j, j, j, i, Key::Char('2'), j];
    assert_eq!(
        screen_of(&[&link[..], &[help, Key::Char('q'), i, Key::Char('2')]].concat()),
        screen_of(&link)
    );
}

fn colored(color: ColorScheme) -> BrowserOptions {
    BrowserOptions {
        show_percent: true,
        show_item_count: true,
        show_mtime: true,
        color,
        ..imported()
    }
}

#[test]
fn color_off() {
    let tree = tree_of(SOURCE, false);
    let options = colored(ColorScheme::Off);
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (100, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                             [imported]"
    "--- /home/user/project -----------------------------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [ 50.0% ##############]      2                   no mtime /src              "
    "!   4.0 KiB             [ 12.5% ####          ]      0                   no mtime /unreadable       "
    "e   4.0 KiB             [ 12.5% ####          ]      0                   no mtime /empty            "
    "    4.0 KiB             [ 12.5% ####          ]                          no mtime  README.md        "
    "H   4.0 KiB             [ 12.5% ####          ]                          no mtime  also-linked      "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15                                 "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ....................................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn color_dark() {
    let tree = tree_of(SOURCE, false);
    let options = colored(ColorScheme::Dark);
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (100, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                             [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [ 50.0% ##############]      2                   no mtime /src             █"
    "!   4.0 KiB             [ 12.5% ####          ]      0                   no mtime /unreadable      █"
    "e   4.0 KiB             [ 12.5% ####          ]      0                   no mtime /empty           │"
    "    4.0 KiB             [ 12.5% ####          ]                          no mtime  README.md       │"
    "H   4.0 KiB             [ 12.5% ####          ]                          no mtime  also-linked     │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15                                 "
    ...................................................B......................................BBBBBBBBBB
    ...............BBBBBBB..............................................................................
    .........................BBBBB....................................................BBBB..............
    .........................BBBBB....................................................BBBBBBBBBBB.......
    .........................BBBBB....................................................BBBBBB............
    .........................BBBBB......................................................................
    .........................BBBBB......................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU....RRRUUUUU......YYYYY..VVVIIIHHHZZZRR..EEEEEE..EEEEEEEEEEEEEEEEEEEEEEEEE.BBBB.............L
    R.DDDDD..................YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBBBBBBB......L
    G.DDDDD..................YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBB...........F
    ..DDDDD..................YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG..................F
    P.DDDDD..................YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG..................F
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ....................................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS.
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background() {
    let tree = tree_of(SOURCE, false);
    let options = colored(ColorScheme::DarkBackground);
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (100, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                             [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [ 50.0% ##############]      2                   no mtime /src             █"
    "!   4.0 KiB             [ 12.5% ####          ]      0                   no mtime /unreadable      █"
    "e   4.0 KiB             [ 12.5% ####          ]      0                   no mtime /empty           │"
    "    4.0 KiB             [ 12.5% ####          ]                          no mtime  README.md       │"
    "H   4.0 KiB             [ 12.5% ####          ]                          no mtime  also-linked     │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15                                 "
    ...................................................B......................................BBBBBBBBBB
    ...............BBBBBBB..............................................................................
    .........................BBBBB....................................................BBBB..............
    .........................BBBBB....................................................BBBBBBBBBBB.......
    .........................BBBBB....................................................BBBBBB............
    .........................BBBBB......................................................................
    .........................BBBBB......................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLLRRRUUUUULLLLLLYYYYYLLVVVIIIHHHZZZRRLLEEEEEELLEEEEEEEEEEEEEEEEEEEEEEEEELBBBBLLLLLLLLLLLLLL
    RLDDDDDLLLLLLLLLLLLLLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBBBBBBLLLLLLL
    GLDDDDDLLLLLLLLLLLLLLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBLLLLLLLLLLLF
    LLDDDDDLLLLLLLLLLLLLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLF
    PLDDDDDLLLLLLLLLLLLLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLF
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_readonly_apparent_size() {
    let tree = tree_of(HIDDEN.as_bytes(), false);
    let options = BrowserOptions {
        can_delete: false,
        show_blocks: false,
        color: ColorScheme::Dark,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 14)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [readonly]"
    "─── /data ──────────────────────────────────────────────────────────────────────"
    "   40.0 KiB             [###########]  .big                                     "
    "   24.0 KiB             [######     ] /photos                                   "
    "   10.0 KiB             [##         ]  notes.txt                                "
    "    8.0 KiB             [##         ]  backup~                                  "
    "    4.5 KiB S 512.0   B [#          ] /.config                                  "
    "    2.0 KiB             [           ]  a-very-long-file-name.txt                "
    "H 512.0   B             [           ]  settings-link                            "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    ">   0.0   B             [           ] /mnt                                      "
    "                                                                                "
    " Total disk usage:  98.0 KiB  *Apparent size:  92.5 KiB   Items: 12             "
    ...................................................B..................BBBBBBBBBB
    .....BBBB.......................................................................
    ................................................................................
    ......................................BBBBBBB...................................
    ................................................................................
    ................................................................................
    ......................................BBBBBBBB..................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ............................BBBBBBBBBBBBBBBBBB...................BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU..................VVVIIHHZZRR............................................
    ..DDDDD..................VVVIIHHZZRR..BBBBBBB...................................
    ..DDDDD..................VVVIIHHZZRR............................................
    ..DDDDD..................VVVIIHHZZRR............................................
    ..DDDDD....RRRDDDDD......VVVIIHHZZRR..BBBBBBBB..................................
    ..DDDDD..................VVVIIHHZZRR............................................
    P.DDDDD..................VVVIIHHZZRR............................................
    X.DDDDD..................VVVIIHHZZRR..GGGGG.....................................
    X.DDDDD..................VVVIIHHZZRR..GGGGGGGGGGGGG.............................
    X.DDDDD..................VVVIIHHZZRR..GGGG......................................
    ................................................................................
    WQQQQQQQQQQQQQQQQQQUUUUUWWWWWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_readonly_apparent_size() {
    let tree = tree_of(HIDDEN.as_bytes(), false);
    let options = BrowserOptions {
        can_delete: false,
        show_blocks: false,
        color: ColorScheme::DarkBackground,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 14)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [readonly]"
    "─── /data ──────────────────────────────────────────────────────────────────────"
    "   40.0 KiB             [###########]  .big                                     "
    "   24.0 KiB             [######     ] /photos                                   "
    "   10.0 KiB             [##         ]  notes.txt                                "
    "    8.0 KiB             [##         ]  backup~                                  "
    "    4.5 KiB S 512.0   B [#          ] /.config                                  "
    "    2.0 KiB             [           ]  a-very-long-file-name.txt                "
    "H 512.0   B             [           ]  settings-link                            "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    ">   0.0   B             [           ] /mnt                                      "
    "                                                                                "
    " Total disk usage:  98.0 KiB  *Apparent size:  92.5 KiB   Items: 12             "
    ...................................................B..................BBBBBBBBBB
    .....BBBB.......................................................................
    ................................................................................
    ......................................BBBBBBB...................................
    ................................................................................
    ................................................................................
    ......................................BBBBBBBB..................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ............................BBBBBBBBBBBBBBBBBB...................BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLBBBBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLRRRDDDDDLLLLLLVVVIIHHZZRRLLBBBBBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    PLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    WQQQQQQQQQQQQQQQQQQUUUUUWWWWWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_rows() {
    let tree = tree_of(ROWS.as_bytes(), true);
    let options = colored(ColorScheme::Dark);
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &[], (100, 16))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                             [imported]"
    "─── /rows ──────────────────────────────────────────────────────────────────────────────────────────"
    "    2.0 TiB [ 99.8% ##############]                          no mtime  huge                         "
    "    5.0 GiB [  0.2%               ]                          no mtime  large                        "
    "   10.0 MiB [  0.0%               ]         2024-01-01 HH:MM:SS +ZZZZ  medium                       "
    "   20.0 KiB [  0.0%               ]      2                   no mtime /small                        "
    ".   8.0 KiB [  0.0%               ]      1                   no mtime /partial                      "
    "!   4.0 KiB [  0.0%               ]      0                   no mtime /unreadable                   "
    "H   4.0 KiB [  0.0%               ]                          no mtime  link                         "
    "e   4.0 KiB [  0.0%               ]      0                   no mtime /empty                        "
    "  512.0   B [  0.0%               ]                          no mtime  tiny                         "
    "@   0.0   B [  0.0%               ]                          no mtime  socket                       "
    "^   0.0   B [  0.0%               ]                          no mtime /proc                         "
    "<   0.0   B [  0.0%               ]                          no mtime  node_modules                 "
    ">   0.0   B [  0.0%               ]                          no mtime /mnt                          "
    "*Total disk usage:   2.0 TiB   Apparent size:   2.0 TiB   Items: 16                                 "
    ...................................................B......................................BBBBBBBBBB
    .....BBBB...........................................................................................
    ..BBBBB......BBBBB..................................................................................
    ..BBBBB......BBBBB..................................................................................
    ..BBBBB......BBBBB..................................................................................
    .............BBBBB....................................................BBBBBB........................
    .............BBBBB....................................................BBBBBBBB......................
    .............BBBBB....................................................BBBBBBBBBBB...................
    .............BBBBB..................................................................................
    .............BBBBB....................................................BBBBBB........................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .BBBBBBBBBBBBBBBBBBBBBBB......................BBBBB..............BB.................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..AAAAA......YYYYY..VVVIIIHHHZZZRR..........EEEEEEEEEEEEEEEEEEEEEEEEE...............................
    ..AAAAA......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG...............................
    ..YYYYY......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG...............................
    ..DDDDD......YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBB........................
    R.DDDDD......YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBBBB......................
    R.DDDDD......YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBBBBBBB...................
    P.DDDDD......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG...............................
    G.DDDDD......YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBB........................
    ..DDDDD......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG...............................
    G.DDDDD......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG...............................
    X.DDDDD......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG.GGGGG.........................
    X.DDDDD......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG.GGGGGGGGGGGGG.................
    X.DDDDD......YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG.GGGG..........................
    WWWWWWWWWWWWWWWWWWWAAAAAWWWWQQQQQQQQQQQQQQQQQQAAAAAWWWWQQQQQQQQQQYYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ....................................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_rows() {
    let tree = tree_of(ROWS.as_bytes(), true);
    let options = colored(ColorScheme::DarkBackground);
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &[], (100, 16))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                             [imported]"
    "─── /rows ──────────────────────────────────────────────────────────────────────────────────────────"
    "    2.0 TiB [ 99.8% ##############]                          no mtime  huge                         "
    "    5.0 GiB [  0.2%               ]                          no mtime  large                        "
    "   10.0 MiB [  0.0%               ]         2024-01-01 HH:MM:SS +ZZZZ  medium                       "
    "   20.0 KiB [  0.0%               ]      2                   no mtime /small                        "
    ".   8.0 KiB [  0.0%               ]      1                   no mtime /partial                      "
    "!   4.0 KiB [  0.0%               ]      0                   no mtime /unreadable                   "
    "H   4.0 KiB [  0.0%               ]                          no mtime  link                         "
    "e   4.0 KiB [  0.0%               ]      0                   no mtime /empty                        "
    "  512.0   B [  0.0%               ]                          no mtime  tiny                         "
    "@   0.0   B [  0.0%               ]                          no mtime  socket                       "
    "^   0.0   B [  0.0%               ]                          no mtime /proc                         "
    "<   0.0   B [  0.0%               ]                          no mtime  node_modules                 "
    ">   0.0   B [  0.0%               ]                          no mtime /mnt                          "
    "*Total disk usage:   2.0 TiB   Apparent size:   2.0 TiB   Items: 16                                 "
    ...................................................B......................................BBBBBBBBBB
    .....BBBB...........................................................................................
    ..BBBBB......BBBBB..................................................................................
    ..BBBBB......BBBBB..................................................................................
    ..BBBBB......BBBBB..................................................................................
    .............BBBBB....................................................BBBBBB........................
    .............BBBBB....................................................BBBBBBBB......................
    .............BBBBB....................................................BBBBBBBBBBB...................
    .............BBBBB..................................................................................
    .............BBBBB....................................................BBBBBB........................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .............BBBBB..................................................................................
    .BBBBBBBBBBBBBBBBBBBBBBB......................BBBBB..............BB.................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLAAAAALLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLEEEEEEEEEEEEEEEEEEEEEEEEELLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLAAAAALLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLYYYYYLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBLLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBBBLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBBBBBBLLLLLLLLLLLLLLLLLLL
    PLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    GLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    GLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLGGGGGLLLLLLLLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLGGGGGGGGGGGGGLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLGGGGLLLLLLLLLLLLLLLLLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWAAAAAWWWWQQQQQQQQQQQQQQQQQQAAAAAWWWWQQQQQQQQQQYYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_rows_si() {
    let tree = tree_of(ROWS.as_bytes(), true);
    let options = BrowserOptions {
        si: true,
        ..colored(ColorScheme::Dark)
    };
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &[], (100, 16))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                             [imported]"
    "─── /rows ──────────────────────────────────────────────────────────────────────────────────────────"
    "    2.2 TB [ 99.8% ##############]                          no mtime  huge                          "
    "    5.4 GB [  0.2%               ]                          no mtime  large                         "
    "   10.5 MB [  0.0%               ]         2024-01-01 HH:MM:SS +ZZZZ  medium                        "
    "   20.5 kB [  0.0%               ]      2                   no mtime /small                         "
    ".   8.2 kB [  0.0%               ]      1                   no mtime /partial                       "
    "!   4.1 kB [  0.0%               ]      0                   no mtime /unreadable                    "
    "H   4.1 kB [  0.0%               ]                          no mtime  link                          "
    "e   4.1 kB [  0.0%               ]      0                   no mtime /empty                         "
    "  512.0  B [  0.0%               ]                          no mtime  tiny                          "
    "@   0.0  B [  0.0%               ]                          no mtime  socket                        "
    "^   0.0  B [  0.0%               ]                          no mtime /proc                          "
    "<   0.0  B [  0.0%               ]                          no mtime  node_modules                  "
    ">   0.0  B [  0.0%               ]                          no mtime /mnt                           "
    "*Total disk usage:   2.2 TB   Apparent size:   2.2 TB   Items: 16                                   "
    ...................................................B......................................BBBBBBBBBB
    .....BBBB...........................................................................................
    ..BBBBB.....BBBBB...................................................................................
    ..BBBBB.....BBBBB...................................................................................
    ..BBBBB.....BBBBB...................................................................................
    ............BBBBB....................................................BBBBBB.........................
    ............BBBBB....................................................BBBBBBBB.......................
    ............BBBBB....................................................BBBBBBBBBBB....................
    ............BBBBB...................................................................................
    ............BBBBB....................................................BBBBBB.........................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    .BBBBBBBBBBBBBBBBBBBBBBB.....................BBBBB.............BB...................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..AAAAA.....YYYYY..VVVIIIHHHZZZRR..........EEEEEEEEEEEEEEEEEEEEEEEEE................................
    ..AAAAA.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG................................
    ..YYYYY.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG................................
    ..DDDDD.....YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBB.........................
    R.DDDDD.....YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBBBB.......................
    R.DDDDD.....YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBBBBBBB....................
    P.DDDDD.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG................................
    G.DDDDD.....YYYYY..VVVIIIHHHZZZRR..GGGGGG..GGGGGGGGGGGGGGGGGGGGGGGGG.BBBBBB.........................
    ..DDDDD.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG................................
    G.DDDDD.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG................................
    X.DDDDD.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG.GGGGG..........................
    X.DDDDD.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG.GGGGGGGGGGGGG..................
    X.DDDDD.....YYYYY..VVVIIIHHHZZZRR..........GGGGGGGGGGGGGGGGGGGGGGGGG.GGGG...........................
    WWWWWWWWWWWWWWWWWWWAAAAAWWWQQQQQQQQQQQQQQQQQQAAAAAWWWQQQQQQQQQQYYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ....................................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_rows_si() {
    let tree = tree_of(ROWS.as_bytes(), true);
    let options = BrowserOptions {
        si: true,
        ..colored(ColorScheme::DarkBackground)
    };
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &[], (100, 16))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                             [imported]"
    "─── /rows ──────────────────────────────────────────────────────────────────────────────────────────"
    "    2.2 TB [ 99.8% ##############]                          no mtime  huge                          "
    "    5.4 GB [  0.2%               ]                          no mtime  large                         "
    "   10.5 MB [  0.0%               ]         2024-01-01 HH:MM:SS +ZZZZ  medium                        "
    "   20.5 kB [  0.0%               ]      2                   no mtime /small                         "
    ".   8.2 kB [  0.0%               ]      1                   no mtime /partial                       "
    "!   4.1 kB [  0.0%               ]      0                   no mtime /unreadable                    "
    "H   4.1 kB [  0.0%               ]                          no mtime  link                          "
    "e   4.1 kB [  0.0%               ]      0                   no mtime /empty                         "
    "  512.0  B [  0.0%               ]                          no mtime  tiny                          "
    "@   0.0  B [  0.0%               ]                          no mtime  socket                        "
    "^   0.0  B [  0.0%               ]                          no mtime /proc                          "
    "<   0.0  B [  0.0%               ]                          no mtime  node_modules                  "
    ">   0.0  B [  0.0%               ]                          no mtime /mnt                           "
    "*Total disk usage:   2.2 TB   Apparent size:   2.2 TB   Items: 16                                   "
    ...................................................B......................................BBBBBBBBBB
    .....BBBB...........................................................................................
    ..BBBBB.....BBBBB...................................................................................
    ..BBBBB.....BBBBB...................................................................................
    ..BBBBB.....BBBBB...................................................................................
    ............BBBBB....................................................BBBBBB.........................
    ............BBBBB....................................................BBBBBBBB.......................
    ............BBBBB....................................................BBBBBBBBBBB....................
    ............BBBBB...................................................................................
    ............BBBBB....................................................BBBBBB.........................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    ............BBBBB...................................................................................
    .BBBBBBBBBBBBBBBBBBBBBBB.....................BBBBB.............BB...................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLAAAAALLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLEEEEEEEEEEEEEEEEEEEEEEEEELLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLAAAAALLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLYYYYYLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBLLLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBBBLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBBBBBBLLLLLLLLLLLLLLLLLLLL
    PLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    GLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLGGGGGGLLGGGGGGGGGGGGGGGGGGGGGGGGGLBBBBBBLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    GLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLL
    XLDDDDDLLLLLYYYYYLLVVVIIIHHHZZZRRLLLLLLLLLLGGGGGGGGGGGGGGGGGGGGGGGGGLGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWAAAAAWWWQQQQQQQQQQQQQQQQQQAAAAAWWWQQQQQQQQQQYYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_scrollbar_top() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 KiB             [####       ] /unreadable                              █"
    "e   4.0 KiB             [####       ] /empty                                   │"
    "    4.0 KiB             [####       ]  README.md                               │"
    "H   4.0 KiB             [####       ]  also-linked                             │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    ......................................BBBBBBBBBBB...............................
    ......................................BBBBBB....................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU....RRRUUUUU......VVVIIHHZZRR..BBBB.....................................L
    R.DDDDD..................VVVIIHHZZRR..BBBBBBBBBBB..............................L
    G.DDDDD..................VVVIIHHZZRR..BBBBBB...................................F
    ..DDDDD..................VVVIIHHZZRR...........................................F
    P.DDDDD..................VVVIIHHZZRR...........................................F
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS.
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_scrollbar_middle() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Down; 9], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "    0.0   B             [           ]  sparse                                  │"
    "    0.0   B             [           ]  raw \xFF\xFE                            │"
    "    0.0   B             [           ]  quote " backslash ...\x09 control \x01 é█"
    "@   0.0   B             [           ]  socket                                  █"
    "^   0.0   B             [           ] /proc                                    │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..DDDDD..................VVVIIHHZZRR...........................................F
    ..DDDDD..................VVVIIHHZZRR...........................................F
    ..DDDDD..................VVVIIHHZZRR...........................................L
    G.DDDDD..................VVVIIHHZZRR...........................................L
    X.UUUUU..................VVVIIHHZZRR..EEEEE....................................F
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS.
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_scrollbar_bottom() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::PageDown; 3], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "@   0.0   B             [           ]  socket                                  │"
    "^   0.0   B             [           ] /proc                                    │"
    "<   0.0   B             [           ]  node_modules                            │"
    ">   0.0   B             [           ] /mnt                                     █"
    "    0.0   B             [           ]  broken                                  █"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    G.DDDDD..................VVVIIHHZZRR...........................................F
    X.DDDDD..................VVVIIHHZZRR..GGGGG....................................F
    X.DDDDD..................VVVIIHHZZRR..GGGGGGGGGGGGG............................F
    X.DDDDD..................VVVIIHHZZRR..GGGG.....................................L
    ..UUUUU..................VVVIIHHZZRR...........................................L
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS.
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_scrollbar_top() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 KiB             [####       ] /unreadable                              █"
    "e   4.0 KiB             [####       ] /empty                                   │"
    "    4.0 KiB             [####       ]  README.md                               │"
    "H   4.0 KiB             [####       ]  also-linked                             │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    ......................................BBBBBBBBBBB...............................
    ......................................BBBBBB....................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLLRRRUUUUULLLLLLVVVIIHHZZRRLLBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLBBBBBBBBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    GLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLBBBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    PLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_scrollbar_middle() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Down; 9], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "    0.0   B             [           ]  sparse                                  │"
    "    0.0   B             [           ]  raw \xFF\xFE                            │"
    "    0.0   B             [           ]  quote " backslash ...\x09 control \x01 é█"
    "@   0.0   B             [           ]  socket                                  █"
    "^   0.0   B             [           ] /proc                                    │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    GLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    XLUUUUULLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLEEEEELLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_scrollbar_bottom() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::PageDown; 3], (80, 8)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "@   0.0   B             [           ]  socket                                  │"
    "^   0.0   B             [           ] /proc                                    │"
    "<   0.0   B             [           ]  node_modules                            │"
    ">   0.0   B             [           ] /mnt                                     █"
    "    0.0   B             [           ]  broken                                  █"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    GLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    XLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    XLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLGGGGGGGGGGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    XLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLGGGGLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLUUUUULLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_graph() {
    let tree = tree_of(GRAPH.as_bytes(), false);
    let options = BrowserOptions {
        show_percent: true,
        graph_style: GraphStyle::EighthBlock,
        color: ColorScheme::Dark,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /graph ─────────────────────────────────────────────────────────────────────"
    "   44.0 KiB [ 48.6% ███████████]  a                                             "
    "   30.0 KiB [ 33.1% ███████▌   ]  b                                             "
    "   12.0 KiB [ 13.3% ███        ]  c                                             "
    "    4.0 KiB [  4.4% █          ]  d                                             "
    "  512.0   B [  0.6% ▏          ]  e                                             "
    "    0.0   B [  0.0%            ]  f                                             "
    "*Total disk usage:  90.5 KiB   Apparent size:  90.5 KiB   Items: 6              "
    ...................................................B..................BBBBBBBBBB
    .....BBBBB......................................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .BBBBBBBBBBBBBBBBBB..............................................B..............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU......YYYYY..VVVIIHHZZRR.................................................
    ..DDDDD......YYYYY..VVVIIHHZZRR.................................................
    ..DDDDD......YYYYY..VVVIIHHZZRR.................................................
    ..DDDDD......YYYYY..VVVIIHHZZRR.................................................
    ..DDDDD......YYYYY..VVVIIHHZZRR.................................................
    ..DDDDD......YYYYY..VVVIIHHZZRR.................................................
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQUUUUUWWWWQQQQQQQQQQYWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_graph() {
    let tree = tree_of(GRAPH.as_bytes(), false);
    let options = BrowserOptions {
        show_percent: true,
        graph_style: GraphStyle::EighthBlock,
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[], (80, 9)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /graph ─────────────────────────────────────────────────────────────────────"
    "   44.0 KiB [ 48.6% ███████████]  a                                             "
    "   30.0 KiB [ 33.1% ███████▌   ]  b                                             "
    "   12.0 KiB [ 13.3% ███        ]  c                                             "
    "    4.0 KiB [  4.4% █          ]  d                                             "
    "  512.0   B [  0.6% ▏          ]  e                                             "
    "    0.0   B [  0.0%            ]  f                                             "
    "*Total disk usage:  90.5 KiB   Apparent size:  90.5 KiB   Items: 6              "
    ...................................................B..................BBBBBBBBBB
    .....BBBBB......................................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .............BBBBB..............................................................
    .BBBBBBBBBBBBBBBBBB..............................................B..............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLLLLYYYYYLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLYYYYYLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLYYYYYLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLYYYYYLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLYYYYYLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLYYYYYLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQUUUUUWWWWQQQQQQQQQQYWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_info() {
    let tree = tree_of(SOURCE, true);
    let options = BrowserOptions {
        si: true,
        extended: true,
        color: ColorScheme::Dark,
        ..imported()
    };
    let keys = [Key::Down, Key::Down, Key::Down, Key::Down, Key::Char('i')];
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &keys, (80, 16))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.4 kB S   4.1 kB [###########] /src                                        "
    "!   4.1 kB╭── Item info ───────────────────────────1:Info───2:Links──╮          "
    "e   4.1 kB│                                                          │          "
    "    4.1 kB│  Name: also-linked                                       │          "
    "H   4.1 kB│  Mode: -rw-r--r--  UID: 1000   GID: 1000                 │          "
    "    0.0  B│  Last modified: 2023-11-14 HH:MM:SS +ZZZZ                │          "
    "    0.0  B│     Disk usage:   4.1 kB (4,096)                         │          "
    "    0.0  B│  Apparent size: 300.0  B (300)                           │rol \x01 é"
    "@   0.0  B│     Link count: 2      Inode: 104                        │          "
    "^   0.0  B│                                                          │          "
    "<   0.0  B│                             Press i to close this window │          "
    ">   0.0  B╰──────────────────────────────────────────────────────────╯          "
    "    0.0  B            [           ]  broken                                     "
    "*Total disk usage:  32.8 kB   Apparent size:   1.1 MB   Items: 15               "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ....................................BBBB........................................
    .............BBBBBBBBBBB...........................B........B...................
    ................................................................................
    .............BBBBBB.............................................................
    .............BBBBBB..........BBBBBBB......BBBBBB................................
    .............BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB...........................
    .............BBBBBBBBBBBBBBB..........BBBBB.....................................
    .............BBBBBBBBBBBBBBB..........BBB.......................................
    .............BBBBBBBBBBBBBBBB....BBBBBBBBB......................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB..........................BBBBB.............BB...............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..DDDDD...RRRDDDDD.....VVVIIHHZZRR..BBBB........................................
    R.DDDDD...FFFCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFOWWWWWFFFO......FFF..........
    G.DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    P.UUUUU...F..........................................................F..........
    ..DDDDD...F.................YYYYYYYYYYYYYYYYYYYYYYYYY................F..........
    ..DDDDD...F.................DDDDD.....YYYYY..........................F..........
    ..DDDDD...F.................DDDDD.....YYY............................F..........
    G.DDDDD...F.................Y........................................F..........
    X.DDDDD...F..........................................................F..........
    X.DDDDD...F...................................O......................F..........
    X.DDDDD...FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    ..DDDDD................VVVIIHHZZRR..............................................
    WWWWWWWWWWWWWWWWWWWUUUUUWWWQQQQQQQQQQQQQQQQQQYYYYYWWWQQQQQQQQQQYYWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    ................................................................................
    ...................................................NNNNNN.......................
    ................................................................................
    ................................................................................
    SSSSSSSSSS............................................................SSSSSSSSSS
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_info() {
    let tree = tree_of(SOURCE, true);
    let options = BrowserOptions {
        si: true,
        extended: true,
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    let keys = [Key::Down, Key::Down, Key::Down, Key::Down, Key::Char('i')];
    assert_snapshot!(redact_times(&screen(&tree, root(&tree), &options, &keys, (80, 16))), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.4 kB S   4.1 kB [###########] /src                                        "
    "!   4.1 kB╭── Item info ───────────────────────────1:Info───2:Links──╮          "
    "e   4.1 kB│                                                          │          "
    "    4.1 kB│  Name: also-linked                                       │          "
    "H   4.1 kB│  Mode: -rw-r--r--  UID: 1000   GID: 1000                 │          "
    "    0.0  B│  Last modified: 2023-11-14 HH:MM:SS +ZZZZ                │          "
    "    0.0  B│     Disk usage:   4.1 kB (4,096)                         │          "
    "    0.0  B│  Apparent size: 300.0  B (300)                           │rol \x01 é"
    "@   0.0  B│     Link count: 2      Inode: 104                        │          "
    "^   0.0  B│                                                          │          "
    "<   0.0  B│                             Press i to close this window │          "
    ">   0.0  B╰──────────────────────────────────────────────────────────╯          "
    "    0.0  B            [           ]  broken                                     "
    "*Total disk usage:  32.8 kB   Apparent size:   1.1 MB   Items: 15               "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ....................................BBBB........................................
    .............BBBBBBBBBBB...........................B........B...................
    ................................................................................
    .............BBBBBB.............................................................
    .............BBBBBB..........BBBBBBB......BBBBBB................................
    .............BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB...........................
    .............BBBBBBBBBBBBBBB..........BBBBB.....................................
    .............BBBBBBBBBBBBBBB..........BBB.......................................
    .............BBBBBBBBBBBBBBBB....BBBBBBBBB......................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB..........................BBBBB.............BB...............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLDDDDDLLLRRRDDDDDLLLLLVVVIIHHZZRRLLBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLFFFCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFOWWWWWFFFOLLLLLLFFFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    PLUUUUULLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLYYYYYYYYYYYYYYYYYYYYYYYYYLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLDDDDDLLLLLYYYYYLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLDDDDDLLLLLYYYLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLYLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    LLDDDDDLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWUUUUUWWWQQQQQQQQQQQQQQQQQQYYYYYWWWQQQQQQQQQQYYWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKNNNNNNKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_info_links() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    let keys = [
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Char('i'),
        Key::Char('2'),
        Key::Down,
    ];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 16)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── Item info ───────────────────────────1:Info───2:Links──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│ */also-linked                                            │          "
    "    4.0 Ki│  src/linked                                              │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │rol \x01 é"
    "@   0.0   │                                                          │          "
    "^   0.0   │                                                          │          "
    "<   0.0   │                                                          │          "
    ">   0.0   │     2/2                     Press i to close this window │          "
    "    0.0   ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB...........................B........B...................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..DDDDD...FFFCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFO.....FFFOWWWWWWFFF..........
    R.DDDDD...F..........................................................F..........
    G.DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    P.UUUUU...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    G.DDDDD...F..........................................................F..........
    X.DDDDD...F..........................................................F..........
    X.DDDDD...F..........................................................F..........
    X.DDDDD...F...................................O......................F..........
    ..DDDDD...FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    ............................................................NNNNNNN.............
    ................................................................................
    ................................................................................
    ............SSSSSSSSSSS.........................................................
    SSSSSSSSSS............................................................SSSSSSSSSS
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_help() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('?')], (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── ncdu help ────────────────1:Keys───2:Format───3:About──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│       up, k Move cursor up                               │          "
    "    4.0 Ki│     down, j Move cursor down                             │          "
    "H   4.0 Ki│ right/enter Open selected directory                      │          "
    "    0.0   │  left, <, h Open parent directory                        │          "
    "    0.0   │           n Sort by name (ascending/descending)          │          "
    "    0.0   │           s Sort by size (ascending/descending)          │rol \x01 é"
    "@   0.0   │           C Sort by items (ascending/descending)         │          "
    "^   0.0   │           M Sort by mtime (-e flag)                      │          "
    "<   0.0   │           d Delete selected file or directory            │          "
    ">   0.0   │           t Toggle dirs before files when sorting        │          "
    "    0.0   │                        -- more --                        │          "
    "          │                                         Press q to close │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB................B........B..........B...................
    ................................................................................
    ..................BBBBB.........................................................
    ................BBBBBBB.........................................................
    ............BBBBBBBBBBB.........................................................
    .............BBBBBBBBBB.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU...FFFCCCCCCCCCCCFFFFFFFFFFFFFFFFOWWWWWFFFO.......FFFO......FFF..........
    R.DDDDD...F..........................................................F..........
    G.DDDDD...F.......OOOOO..............................................F..........
    ..DDDDD...F.....OOOOOOO..............................................F..........
    P.DDDDD...F.OOOOOOOOOOO..............................................F..........
    ..DDDDD...F..OOOOOOOOOO..............................................F..........
    ..DDDDD...F...........O..............................................F..........
    ..DDDDD...F...........O..............................................F..........
    G.DDDDD...F...........O..............................................F..........
    X.DDDDD...F...........O..............................................F..........
    X.DDDDD...F...........O..............................................F..........
    X.DDDDD...F...........O..............................................F..........
    ..DDDDD...F..........................................................F..........
    ..........F...............................................O..........F..........
    ..........FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    SSSSSSSSSS..............................NNNNNN........................SSSSSSSSSS
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_help() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('?')], (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── ncdu help ────────────────1:Keys───2:Format───3:About──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│       up, k Move cursor up                               │          "
    "    4.0 Ki│     down, j Move cursor down                             │          "
    "H   4.0 Ki│ right/enter Open selected directory                      │          "
    "    0.0   │  left, <, h Open parent directory                        │          "
    "    0.0   │           n Sort by name (ascending/descending)          │          "
    "    0.0   │           s Sort by size (ascending/descending)          │rol \x01 é"
    "@   0.0   │           C Sort by items (ascending/descending)         │          "
    "^   0.0   │           M Sort by mtime (-e flag)                      │          "
    "<   0.0   │           d Delete selected file or directory            │          "
    ">   0.0   │           t Toggle dirs before files when sorting        │          "
    "    0.0   │                        -- more --                        │          "
    "          │                                         Press q to close │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB................B........B..........B...................
    ................................................................................
    ..................BBBBB.........................................................
    ................BBBBBBB.........................................................
    ............BBBBBBBBBBB.........................................................
    .............BBBBBBBBBB.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ......................B.........................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLFFFCCCCCCCCCCCFFFFFFFFFFFFFFFFOWWWWWFFFOLLLLLLLFFFOLLLLLLFFFLLLLLLLLLL
    RLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLOOOOOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLOOOOOOOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    PLDDDDDLLLFLOOOOOOOOOOOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLOOOOOOOOOOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLOLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKNNNNNNKKKKKKKKKKKKKKKKKKKKKKKKSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_help_format() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    let keys = [Key::Char('?'), Key::Char('2')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── ncdu help ────────────────1:Keys───2:Format───3:About──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│  X  [size] [graph] [file or directory]                   │          "
    "    4.0 Ki│   The X is only present in the following cases:          │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │   ! An error occurred while reading this directory       │          "
    "    0.0   │   . An error occurred while reading a subdirectory       │          "
    "    0.0   │   < File or directory is excluded from the statistics    │rol \x01 é"
    "@   0.0   │   e Empty directory                                      │          "
    "^   0.0   │   > Directory was on another filesystem                  │          "
    "<   0.0   │   @ This is not a file nor a dir (symlink, socket, ...)  │          "
    ">   0.0   │   ^ Excluded Linux pseudo-filesystem                     │          "
    "    0.0   │   H Same file was already counted (hard link)            │          "
    "          │                                         Press q to close │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB................B........B..........B...................
    ................................................................................
    .............BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB..............................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU...FFFCCCCCCCCCCCFFFFFFFFFFFFFFFFO.....FFFOWWWWWWWFFFO......FFF..........
    R.DDDDD...F..........................................................F..........
    G.DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    P.DDDDD...F..........................................................F..........
    ..DDDDD...F...R......................................................F..........
    ..DDDDD...F...R......................................................F..........
    ..DDDDD...F...R......................................................F..........
    G.DDDDD...F...R......................................................F..........
    X.DDDDD...F...R......................................................F..........
    X.DDDDD...F...R......................................................F..........
    X.DDDDD...F...R......................................................F..........
    ..DDDDD...F...R......................................................F..........
    ..........F...............................................O..........F..........
    ..........FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    SSSSSSSSSS.......................................NNNNNNNN.............SSSSSSSSSS
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_help_about() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    let keys = [Key::Char('?'), Key::Char('3')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── ncdu help ────────────────1:Keys───2:Format───3:About──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│                                          NCurses         │          "
    "H   4.0 Ki│                                          Disk            │          "
    "    0.0   │                                          Usage           │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                          [VERSION]           │rol \x01 é"
    "@   0.0   │                                                          │          "
    "^   0.0   │          Written by Yorhel <projects@yorhel.nl>          │          "
    "<   0.0   │               https://dev.yorhel.nl/ncdu                 │          "
    ">   0.0   │                                                          │          "
    "    0.0   │                                                          │          "
    "          │                                         Press q to close │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB................B........B..........B...................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .....................................................BBBBB......................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU...FFFCCCCCCCCCCCFFFFFFFFFFFFFFFFO.....FFFO.......FFFOWWWWWWFFF..........
    R.DDDDD...F..........................................................F..........
    G.DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    P.DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................YYYYY...........F..........
    G.DDDDD...F..........................................................F..........
    X.DDDDD...F..........................................................F..........
    X.DDDDD...F..........................................................F..........
    X.DDDDD...F..........................................................F..........
    ..DDDDD...F..........................................................F..........
    ..........F...............................................O..........F..........
    ..........FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    SSSSSSSSSS..................................................NNNNNNN...SSSSSSSSSS
    ................................................................................
    ................................................................................
    ......................SSSSSS..SSSSS......SS..SS..S..............................
    ......................SS..SS..SS.........SS..SS..S..............................
    ......................SS..SS..SS.....SSSSSS..SS..S..............................
    ......................SS..SS..SS.....SS..SS..SS..S..............................
    ......................SS..SS..SSSSS..SSSSSS..SSSSS..............................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_info_links() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    let keys = [
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Char('i'),
        Key::Char('2'),
        Key::Down,
    ];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 16)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── Item info ───────────────────────────1:Info───2:Links──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│ */also-linked                                            │          "
    "    4.0 Ki│  src/linked                                              │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │rol \x01 é"
    "@   0.0   │                                                          │          "
    "^   0.0   │                                                          │          "
    "<   0.0   │                                                          │          "
    ">   0.0   │     2/2                     Press i to close this window │          "
    "    0.0   ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB...........................B........B...................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLDDDDDLLLFFFCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFOLLLLLFFFOWWWWWWFFFLLLLLLLLLL
    RLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    PLUUUUULLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLOLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKNNNNNNNKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKSSSSSSSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_help_format() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    let keys = [Key::Char('?'), Key::Char('2')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── ncdu help ────────────────1:Keys───2:Format───3:About──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│  X  [size] [graph] [file or directory]                   │          "
    "    4.0 Ki│   The X is only present in the following cases:          │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │   ! An error occurred while reading this directory       │          "
    "    0.0   │   . An error occurred while reading a subdirectory       │          "
    "    0.0   │   < File or directory is excluded from the statistics    │rol \x01 é"
    "@   0.0   │   e Empty directory                                      │          "
    "^   0.0   │   > Directory was on another filesystem                  │          "
    "<   0.0   │   @ This is not a file nor a dir (symlink, socket, ...)  │          "
    ">   0.0   │   ^ Excluded Linux pseudo-filesystem                     │          "
    "    0.0   │   H Same file was already counted (hard link)            │          "
    "          │                                         Press q to close │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB................B........B..........B...................
    ................................................................................
    .............BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB..............................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLFFFCCCCCCCCCCCFFFFFFFFFFFFFFFFOLLLLLFFFOWWWWWWWFFFOLLLLLLFFFLLLLLLLLLL
    RLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    PLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLOLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKNNNNNNNNKKKKKKKKKKKKKSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_help_about() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    let keys = [Key::Char('?'), Key::Char('3')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 Ki╭── ncdu help ────────────────1:Keys───2:Format───3:About──╮          "
    "!   4.0 Ki│                                                          │          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│                                          NCurses         │          "
    "H   4.0 Ki│                                          Disk            │          "
    "    0.0   │                                          Usage           │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                          [VERSION]           │rol \x01 é"
    "@   0.0   │                                                          │          "
    "^   0.0   │          Written by Yorhel <projects@yorhel.nl>          │          "
    "<   0.0   │               https://dev.yorhel.nl/ncdu                 │          "
    ">   0.0   │                                                          │          "
    "    0.0   │                                                          │          "
    "          │                                         Press q to close │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    .............BBBBBBBBBBB................B........B..........B...................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .....................................................BBBBB......................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........................................................B.....................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLFFFCCCCCCCCCCCFFFFFFFFFFFFFFFFOLLLLLFFFOLLLLLLLFFFOWWWWWWFFFLLLLLLLLLL
    RLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    PLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLYYYYYLLLLLLLLLLLFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    XLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLOLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKNNNNNNNKKKSSSSSSSSSS
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKSSSSSSKKSSSSSKKKKKKSSKKSSKKSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKSSKKSSKKSSKKKKKKKKKSSKKSSKKSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKSSKKSSKKSSKKKKKSSSSSSKKSSKKSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKSSKKSSKKSSKKKKKSSKKSSKKSSKKSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKSSKKSSKKSSSSSKKSSSSSSKKSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_quit_confirmation() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        confirm_quit: true,
        color: ColorScheme::Dark,
        ..imported()
    };
    let keys = [Key::Down, Key::Down, Key::Char('q')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 10)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 KiB             [####╭── Confirm quit ────╮                            █"
    "e   4.0 KiB             [####│                    │                            █"
    "    4.0 KiB             [####│ Really quit? (y/N) │                            █"
    "H   4.0 KiB             [####╰────────────────────╯                            │"
    "    0.0   B             [           ]  sparse                                  │"
    "    0.0   B             [           ]  raw \xFF\xFE                            │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    ................................BBBBBBBBBBBBBB..................................
    ................................................................................
    .............................................B.B................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..DDDDD....RRRDDDDD......VVVIIHHZZRR..BBBB.....................................L
    R.DDDDD..................VVVIFFFCCCCCCCCCCCCCCFFFFF............................L
    E.UUUUU..................VVVIF....................F............................L
    ..DDDDD..................VVVIF...............O.O..F............................L
    P.DDDDD..................VVVIFFFFFFFFFFFFFFFFFFFFFF............................F
    ..DDDDD..................VVVIIHHZZRR...........................................F
    ..DDDDD..................VVVIIHHZZRR...........................................F
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    ................................................................................
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSS......................SSSSSSSSSSSSSSSSSSSSSSSSSSSS.
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_quit_confirmation() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        confirm_quit: true,
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    let keys = [Key::Down, Key::Down, Key::Char('q')];
    assert_snapshot!(screen(&tree, root(&tree), &options, &keys, (80, 10)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 KiB             [####╭── Confirm quit ────╮                            █"
    "e   4.0 KiB             [####│                    │                            █"
    "    4.0 KiB             [####│ Really quit? (y/N) │                            █"
    "H   4.0 KiB             [####╰────────────────────╯                            │"
    "    0.0   B             [           ]  sparse                                  │"
    "    0.0   B             [           ]  raw \xFF\xFE                            │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    ................................BBBBBBBBBBBBBB..................................
    ................................................................................
    .............................................B.B................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLDDDDDLLLLRRRDDDDDLLLLLLVVVIIHHZZRRLLBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLLLLLLLLLLLLLLLLVVVIFFFCCCCCCCCCCCCCCFFFFFLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    ELUUUUULLLLLLLLLLLLLLLLLLVVVIFLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIFLLLLLLLLLLLLLLLOLOLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    PLDDDDDLLLLLLLLLLLLLLLLLLVVVIFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSKKKKKKKKKKKKKKKKKKKKKKSSSSSSSSSSSSSSSSSSSSSSSSSSSSK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_message() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('d')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 Ki╭── Message ───────────────────────────────────────────────╮         █"
    "e   4.0 Ki│                                                          │         █"
    "    4.0 Ki│ File deletion is disabled.                               │         █"
    "H   4.0 Ki│ Re-run with --enable-delete to enable this option.       │         █"
    "    0.0   │                                                          │         █"
    "    0.0   │                                Press any key to continue │         │"
    "    0.0   ╰──────────────────────────────────────────────────────────╯ol \x01 é│"
    "@   0.0   B             [           ]  socket                                  │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU....RRRUUUUU......VVVIIHHZZRR..BBBB.....................................L
    R.DDDDD...FFFCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF.........L
    G.DDDDD...F..........................................................F.........L
    ..DDDDD...F..........................................................F.........L
    P.DDDDD...F..........................................................F.........L
    ..DDDDD...F..........................................................F.........L
    ..DDDDD...F..........................................................F.........F
    ..DDDDD...FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF.........F
    G.DDDDD..................VVVIIHHZZRR...........................................F
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS.
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_message() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('d')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help         [imported]"
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 Ki╭── Message ───────────────────────────────────────────────╮         █"
    "e   4.0 Ki│                                                          │         █"
    "    4.0 Ki│ File deletion is disabled.                               │         █"
    "H   4.0 Ki│ Re-run with --enable-delete to enable this option.       │         █"
    "    0.0   │                                                          │         █"
    "    0.0   │                                Press any key to continue │         │"
    "    0.0   ╰──────────────────────────────────────────────────────────╯ol \x01 é│"
    "@   0.0   B             [           ]  socket                                  │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B..................BBBBBBBBBB
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWKKKKKKKKKK
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLLRRRUUUUULLLLLLVVVIIHHZZRRLLBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLFFFCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    PLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLF
    LLDDDDDLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLF
    GLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_delete_confirmation() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('d')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 Ki╭── Confirm delete ────────────────────────────────────────╮         █"
    "e   4.0 Ki│ Are you sure you want to delete "src"                    │         █"
    "    4.0 Ki│                 and all of its contents?                 │         █"
    "H   4.0 Ki│                                                          │         █"
    "    0.0   │              yes       no    don't ask me again          │         █"
    "    0.0   ╰──────────────────────────────────────────────────────────╯         │"
    "    0.0   B             [           ]  quote " backslash ...\x09 control \x01 é│"
    "@   0.0   B             [           ]  socket                                  │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B............................
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    .............BBBBBBBBBBBBBBBB...................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    FFF.GGGGGGGGGGGBBBBBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ..UUUUU....RRRUUUUU......VVVIIHHZZRR..BBBB.....................................L
    R.DDDDD...FFFCCCCCCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF.........L
    G.DDDDD...F..........................................................F.........L
    ..DDDDD...F..........................................................F.........L
    P.DDDDD...F..........................................................F.........L
    ..DDDDD...F..........................................................F.........L
    ..DDDDD...FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF.........F
    ..DDDDD..................VVVIIHHZZRR...........................................F
    G.DDDDD..................VVVIIHHZZRR...........................................F
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    ................................................................................
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS.
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ...................................SS...........................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_delete_confirmation() {
    let tree = tree_of(SOURCE, false);
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..BrowserOptions::default()
    };
    assert_snapshot!(screen(&tree, root(&tree), &options, &[Key::Char('d')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                   "
    "─── /home/user/project ─────────────────────────────────────────────────────────"
    "   16.0 KiB S   4.0 KiB [###########] /src                                     █"
    "!   4.0 Ki╭── Confirm delete ────────────────────────────────────────╮         █"
    "e   4.0 Ki│ Are you sure you want to delete "src"                    │         █"
    "    4.0 Ki│                 and all of its contents?                 │         █"
    "H   4.0 Ki│                                                          │         █"
    "    0.0   │              yes       no    don't ask me again          │         █"
    "    0.0   ╰──────────────────────────────────────────────────────────╯         │"
    "    0.0   B             [           ]  quote " backslash ...\x09 control \x01 é│"
    "@   0.0   B             [           ]  socket                                  │"
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    ...................................................B............................
    ...............BBBBBBB..........................................................
    ......................................BBBB......................................
    .............BBBBBBBBBBBBBBBB...................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .BBBBBBBBBBBBBBBBBB...........................BBBBB..............BB.............
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    FFFLGGGGGGGGGGGBBBBBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLUUUUULLLLRRRUUUUULLLLLLVVVIIHHZZRRLLBBBBLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    RLDDDDDLLLFFFCCCCCCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    GLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    PLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLDDDDDLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLF
    LLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    GLDDDDDLLLLLLLLLLLLLLLLLLVVVIIHHZZRRLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLF
    WWWWWWWWWWWWWWWWWWWUUUUUWWWWQQQQQQQQQQQQQQQQQQYYYYYWWWWQQQQQQQQQQYYWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_delete_progress() {
    let (directory, mut tree) = on_disk(DELETE, &DELETE_FILES);
    let mut options = BrowserOptions {
        confirm_delete: false,
        color: ColorScheme::Dark,
        ..BrowserOptions::default()
    };
    let mut browser = Browser::new(&tree, root(&tree), &options, &mut |_| {});
    let action = browser
        .key_input(&mut tree, &mut options, Key::Char('d'), 12, &mut |_| {})
        .expect("key is handled");
    assert_eq!(action, Action::Delete);
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).expect("terminal opens");
    let mut drawn = false;
    browser.delete(&mut tree, &mut |deletion, tree, _| {
        if !drawn {
            terminal
                .draw(|frame| deletion.draw(frame, tree, &options))
                .expect("deletion draws");
            drawn = true;
        }
    });
    assert_snapshot!(render(&terminal), @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ╭── Deleting... ───────────────────────────────────────────╮          "
    "          │                                                          │          "
    "          │ /top                                                     │          "
    "          │                                                          │          "
    "          │                                        Press q to abort  │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBBBB......................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .........................................................B......................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........FFFCCCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    ..........F..........................................................F..........
    ..........F..........................................................F..........
    ..........F..........................................................F..........
    ..........F..............................................O...........F..........
    ..........FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    "#);
    assert!(!directory.path().join("top").exists());
}

#[test]
fn color_dark_background_delete_progress() {
    let (directory, mut tree) = on_disk(DELETE, &DELETE_FILES);
    let mut options = BrowserOptions {
        confirm_delete: false,
        color: ColorScheme::DarkBackground,
        ..BrowserOptions::default()
    };
    let mut browser = Browser::new(&tree, root(&tree), &options, &mut |_| {});
    let action = browser
        .key_input(&mut tree, &mut options, Key::Char('d'), 12, &mut |_| {})
        .expect("key is handled");
    assert_eq!(action, Action::Delete);
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).expect("terminal opens");
    let mut drawn = false;
    browser.delete(&mut tree, &mut |deletion, tree, _| {
        if !drawn {
            terminal
                .draw(|frame| deletion.draw(frame, tree, &options))
                .expect("deletion draws");
            drawn = true;
        }
    });
    assert_snapshot!(render(&terminal), @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ╭── Deleting... ───────────────────────────────────────────╮          "
    "          │                                                          │          "
    "          │ /top                                                     │          "
    "          │                                                          │          "
    "          │                                        Press q to abort  │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBBBB......................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .........................................................B......................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLFFFCCCCCCCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLOLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    "#);
    assert!(!directory.path().join("top").exists());
}

#[test]
fn color_dark_delete_error() {
    let (directory, tree) = on_disk(READ_ONLY, &["ro/a", "ro/b"]);
    let _read_only = ReadOnly::new(directory.path().join("ro"));
    let keys = [Key::Char('d'), Key::Left, Key::Enter];
    let options = BrowserOptions {
        color: ColorScheme::Dark,
        ..BrowserOptions::default()
    };
    let screen = screen(&tree, root(&tree), &options, &keys, (80, 12));
    assert_snapshot!(screen, @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ╭── Error ─────────────────────────────────────────────────╮          "
    "          │ Error deleting ro/b                                      │          "
    "          │   Access denied                                          │          "
    "          │                                                          │          "
    "          │             abort    ignore    ignore all                │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBB............................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..........FFFCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    ..........F..........................................................F..........
    ..........F..........................................................F..........
    ..........F..........................................................F..........
    ..........F..........................................................F..........
    ..........FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF..........
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ........................SSSSS...................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    "#);
}

#[test]
fn color_dark_background_delete_error() {
    let (directory, tree) = on_disk(READ_ONLY, &["ro/a", "ro/b"]);
    let _read_only = ReadOnly::new(directory.path().join("ro"));
    let keys = [Key::Char('d'), Key::Left, Key::Enter];
    let options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..BrowserOptions::default()
    };
    let screen = screen(&tree, root(&tree), &options, &keys, (80, 12));
    assert_snapshot!(screen, @r#"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    "          ╭── Error ─────────────────────────────────────────────────╮          "
    "          │ Error deleting ro/b                                      │          "
    "          │   Access denied                                          │          "
    "          │                                                          │          "
    "          │             abort    ignore    ignore all                │          "
    "          ╰──────────────────────────────────────────────────────────╯          "
    "                                                                                "
    "                                                                                "
    "                                                                                "
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBB............................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLFFFCCCCCCCFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLFLLLLLLLLLL
    LLLLLLLLLLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKSSSSSKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    "#);
}

#[test]
fn color_dark_from_file_loading() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../duit/tests/fixtures/tree.ncdu");
    let file = File::open(path).expect("export is opened");
    let reader = BinaryReader::open(file).expect("index is read");
    let mut options = BrowserOptions {
        color: ColorScheme::Dark,
        ..imported()
    };
    let (mut browser, mut tree) = Browser::open(reader, &options, &mut |_| {})
        .expect("root is read")
        .expect("root is a directory");
    let mut terminal = Terminal::new(TestBackend::new(80, 6)).expect("terminal opens");
    browser
        .key_input(&mut tree, &mut options, Key::Enter, 6, &mut |loading| {
            terminal
                .draw(|frame| loading.draw(frame))
                .expect("loading draws");
        })
        .expect("key is handled");
    assert_snapshot!(render(&terminal), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "─── /home/user/project/src ─────────────────────────────────────────────────────"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    " Loading... 2                                                                   "
    ...................................................B.................BBBBBBBBBBB
    .......................BBB......................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ............B...................................................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWKKKKKKKKKKK
    FFF.GGGGGGGGGGGGGGGGGGGBBB.FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    ................................................................................
    ................................................................................
    ................................................................................
    QQQQQQQQQQQQYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAAA
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn color_dark_background_from_file_loading() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../duit/tests/fixtures/tree.ncdu");
    let file = File::open(path).expect("export is opened");
    let reader = BinaryReader::open(file).expect("index is read");
    let mut options = BrowserOptions {
        color: ColorScheme::DarkBackground,
        ..imported()
    };
    let (mut browser, mut tree) = Browser::open(reader, &options, &mut |_| {})
        .expect("root is read")
        .expect("root is a directory");
    let mut terminal = Terminal::new(TestBackend::new(80, 6)).expect("terminal opens");
    browser
        .key_input(&mut tree, &mut options, Key::Enter, 6, &mut |loading| {
            terminal
                .draw(|frame| loading.draw(frame))
                .expect("loading draws");
        })
        .expect("key is handled");
    assert_snapshot!(render(&terminal), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "─── /home/user/project/src ─────────────────────────────────────────────────────"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    " Loading... 2                                                                   "
    ...................................................B.................BBBBBBBBBBB
    .......................BBB......................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ............B...................................................................
    WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWOWWWWWWWWWWWWWWWWWKKKKKKKKKKK
    FFFLGGGGGGGGGGGGGGGGGGGBBBLFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL
    QQQQQQQQQQQQYWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNAAAAAAAAAAA
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK
    NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN
    "#);
}

#[test]
fn from_file() {
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &[], (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 KiB             [####       ] /empty                                    "
    "    4.0 KiB             [####       ]  README.md                                "
    "H   4.0 KiB             [####       ]  also-linked                              "
    "    0.0   B             [           ]  sparse                                   "
    "    0.0   B             [           ]  raw \xFF\xFE                             "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "^   0.0   B             [           ] /proc                                     "
    "<   0.0   B             [           ]  node_modules                             "
    ">   0.0   B             [           ] /mnt                                      "
    "    0.0   B             [           ]  broken                                   "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_subdirectory() {
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &[Key::Enter], (80, 6)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project/src -----------------------------------------------------"
    "                          /..                                                   "
    "    8.0 KiB [###########]  main.rs                                              "
    "H   4.0 KiB [########   ]  linked                                               "
    "*Total disk usage:  16.0 KiB   Apparent size:   9.2 KiB   Items: 2              "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_enter_parent() {
    let keys = [Key::Down, Key::Enter, Key::Left];
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &keys, (80, 6)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 KiB             [####       ] /empty                                    "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_loading() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../duit/tests/fixtures/tree.ncdu");
    let file = File::open(path).expect("export is opened");
    let reader = BinaryReader::open(file).expect("index is read");
    let mut options = imported();
    let (mut browser, mut tree) = Browser::open(reader, &options, &mut |_| {})
        .expect("root is read")
        .expect("root is a directory");
    let mut terminal = Terminal::new(TestBackend::new(80, 6)).expect("terminal opens");
    browser
        .key_input(&mut tree, &mut options, Key::Enter, 6, &mut |loading| {
            terminal
                .draw(|frame| loading.draw(frame))
                .expect("loading draws");
        })
        .expect("key is handled");
    assert_snapshot!(render(&terminal), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project/src -----------------------------------------------------"
    "                                                                                "
    "                                                                                "
    "                                                                                "
    " Loading... 2                                                                   "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
    browser
        .key_input(&mut tree, &mut options, Key::Left, 6, &mut |loading| {
            terminal
                .draw(|frame| loading.draw(frame))
                .expect("loading draws");
        })
        .expect("key is handled");
    let screen = terminal.backend().to_string();
    assert_eq!(
        screen.lines().nth(1),
        Some(
            r#""--- /home/user/project ---------------------------------------------------------""#
        )
    );
}

#[test]
fn loading_counts() {
    let tree = tree_of(item_counts(&[("many", 140)]).as_bytes(), false);
    let mut terminal = Terminal::new(TestBackend::new(20, 3)).expect("terminal opens");
    let mut footers = Vec::new();
    Browser::new(
        &tree,
        subdirectory(&tree, b"many"),
        &imported(),
        &mut |loading| {
            terminal
                .draw(|frame| loading.draw(frame))
                .expect("loading draws");
            footers.extend(
                terminal
                    .backend()
                    .to_string()
                    .lines()
                    .nth(2)
                    .map(str::to_owned),
            );
        },
    );
    assert_snapshot!(footers.join("\n"), @r#"
    " Loading... 2       "
    " Loading... 4       "
    " Loading... 6       "
    " Loading... 8       "
    " Loading... 10      "
    " Loading... 12      "
    " Loading... 14      "
    " Loading... 16      "
    " Loading... 18      "
    " Loading... 20      "
    " Loading... 22      "
    " Loading... 24      "
    " Loading... 26      "
    " Loading... 28      "
    " Loading... 30      "
    " Loading... 32      "
    " Loading... 34      "
    " Loading... 36      "
    " Loading... 38      "
    " Loading... 40      "
    " Loading... 42      "
    " Loading... 44      "
    " Loading... 46      "
    " Loading... 48      "
    " Loading... 50      "
    " Loading... 52      "
    " Loading... 54      "
    " Loading... 56      "
    " Loading... 58      "
    " Loading... 60      "
    " Loading... 62      "
    " Loading... 128     "
    " Loading... 130     "
    " Loading... 132     "
    " Loading... 134     "
    " Loading... 136     "
    " Loading... 138     "
    " Loading... 140     "
    "#);
}

#[test]
fn from_file_mtime() {
    let options = BrowserOptions {
        extended: true,
        ..imported()
    };
    let keys = [Key::Char('m'), Key::Char('M')];
    let screen = file_screen("tree-extended.ncdu", &options, &keys, (100, 18));
    assert_snapshot!(redact_times(&screen), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help                            [from file]"
    "--- /home/user/project -----------------------------------------------------------------------------"
    "    0.0   B             [              ]  2023-11-14 HH:MM:SS +ZZZZ  sparse                         "
    "@   0.0   B             [              ]  2023-11-14 HH:MM:SS +ZZZZ  socket                         "
    "!   4.0 KiB             [####          ]  2023-11-14 HH:MM:SS +ZZZZ /unreadable                     "
    "e   4.0 KiB             [####          ]  2023-11-14 HH:MM:SS +ZZZZ /empty                          "
    "H   4.0 KiB             [####          ]  2023-11-14 HH:MM:SS +ZZZZ  also-linked                    "
    "   16.0 KiB S   4.0 KiB [##############]  2023-11-14 HH:MM:SS +ZZZZ /src                            "
    "    4.0 KiB             [####          ]  2023-11-14 HH:MM:SS +ZZZZ  README.md                      "
    "    0.0   B             [              ]                   no mtime  raw \xFF\xFE                   "
    "    0.0   B             [              ]                   no mtime  quote " backsl...control \x01 é"
    "^   0.0   B             [              ]                   no mtime /proc                           "
    "<   0.0   B             [              ]                   no mtime  node_modules                   "
    ">   0.0   B             [              ]                   no mtime /mnt                            "
    "    0.0   B             [              ]                   no mtime  broken                         "
    "                                                                                                    "
    "                                                                                                    "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15                                 "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    ....................................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_blocks() {
    let keys = [Key::Char('n'), Key::Enter];
    assert_snapshot!(file_screen("blocks.ncdu", &imported(), &keys, (80, 10)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /blocks/directory-0 --------------------------------------------------------"
    "                          /..                                                   "
    "    4.0 KiB [###########]  file-with-a-long-name-0                              "
    "    4.0 KiB [###########]  file-with-a-long-name-7                              "
    "    4.0 KiB [###########]  file-with-a-long-name-14                             "
    "    4.0 KiB [###########]  file-with-a-long-name-21                             "
    "    4.0 KiB [###########]  file-with-a-long-name-28                             "
    "    4.0 KiB [###########]  file-with-a-long-name-35                             "
    "*Total disk usage: 176.0 KiB   Apparent size:  10.2 KiB   Items: 43             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_links() {
    let keys = [
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Char('i'),
        Key::Char('2'),
    ];
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 Ki┌── Item info ───────────────────────────1:Info───2:Links──┐          "
    "    4.0 Ki│                                                          │          "
    "H   4.0 Ki│ This feature is not available when reading from file.    │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │          "
    "    0.0   │                                                          │rol \x01 é"
    "@   0.0   │                                                          │          "
    "^   0.0   │                                                          │          "
    "<   0.0   │                             Press i to close this window │          "
    ">   0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  broken                                   "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBB...........................B........#RRRRRR.............
    ................................................................................
    RRRRRRRRRR............................................................RRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_links_down() {
    let keys = [
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Char('i'),
        Key::Char('2'),
        Key::Down,
    ];
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &keys, (80, 18)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 KiB             [####       ] /empty                                    "
    "    4.0 Ki┌── Item info ─────────────────────────────────────────────┐          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │  Name: sparse                                            │          "
    "    0.0   │  Type: File                                              │          "
    "    0.0   │     Disk usage:   0.0   B (0)                            │rol \x01 é"
    "@   0.0   │  Apparent size:   1.0 MiB (1,048,576)                    │          "
    "^   0.0   │                                                          │          "
    "<   0.0   │                             Press i to close this window │          "
    ">   0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  broken                                   "
    "                                                                                "
    "                                                                                "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    .............BBBBBBBBBBB........................................................
    ................................................................................
    RRRRRRRRRR...BBBBBB...................................................RRRRRRRRRR
    .............BBBBBB.............................................................
    .............BBBBBBBBBBBBBBB....................................................
    .............BBBBBBBBBBBBBBB....................................................
    ................................................................................
    ..............................................B.................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_refresh() {
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &[Key::Char('r')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Message ───────────────────────────────────────────────┐          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│ Refresh feature is not available when reading from file. │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │                                Press any key to continue │          "
    "    0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_delete() {
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &[Key::Char('d')], (80, 12)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 Ki┌── Message ───────────────────────────────────────────────┐          "
    "e   4.0 Ki│                                                          │          "
    "    4.0 Ki│ File deletion is not available when reading from file.   │          "
    "H   4.0 Ki│                                                          │          "
    "    0.0   │                                Press any key to continue │          "
    "    0.0   └──────────────────────────────────────────────────────────┘          "
    "    0.0   B             [           ]  quote " backslash \...\x09 control \x01 é"
    "@   0.0   B             [           ]  socket                                   "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    .............BBBBBBBBB..........................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}

#[test]
fn from_file_message_closes() {
    let keys = [Key::Char('d'), Key::Down];
    assert_snapshot!(file_screen("tree.ncdu", &imported(), &keys, (80, 6)), @r#"
    "duit [VERSION] ~ Use the arrow keys to navigate, press ? for help        [from file]"
    "--- /home/user/project ---------------------------------------------------------"
    "   16.0 KiB S   4.0 KiB [###########] /src                                      "
    "!   4.0 KiB             [####       ] /unreadable                               "
    "e   4.0 KiB             [####       ] /empty                                    "
    "*Total disk usage:  32.0 KiB   Apparent size:   1.0 MiB   Items: 15             "
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR#RRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    ................................................................................
    ................................................................................
    R##################RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR
    "#);
}
