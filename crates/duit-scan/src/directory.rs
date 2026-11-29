use std::ffi::CStr;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};

use duit_model::Stat;
use rustix::fs::{Dir, DirEntry};

pub(crate) struct Directory(Source);

enum Source {
    Entries(Dir),
    #[cfg(target_vendor = "apple")]
    Bulk(bulk::Bulk),
}

pub(crate) struct Listed {
    name: Name,
    pub(crate) stat: Option<(Stat, bool)>,
}

enum Name {
    Entry(DirEntry),
    #[cfg(target_vendor = "apple")]
    Owned(std::ffi::CString),
}

impl Listed {
    pub(crate) fn name(&self) -> &CStr {
        match &self.name {
            Name::Entry(entry) => entry.file_name(),
            #[cfg(target_vendor = "apple")]
            Name::Owned(name) => name,
        }
    }
}

impl Directory {
    #[cfg(target_vendor = "apple")]
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the other platforms, where `fdopendir` can fail"
    )]
    pub(crate) fn new(fd: OwnedFd) -> rustix::io::Result<Self> {
        Ok(Self(Source::Bulk(bulk::Bulk::new(fd))))
    }

    #[cfg(not(target_vendor = "apple"))]
    pub(crate) fn new(fd: OwnedFd) -> rustix::io::Result<Self> {
        Dir::new(fd).map(|entries| Self(Source::Entries(entries)))
    }

    pub(crate) fn fd(&self) -> io::Result<BorrowedFd<'_>> {
        match &self.0 {
            Source::Entries(entries) => Ok(entries.fd()?),
            #[cfg(target_vendor = "apple")]
            Source::Bulk(bulk) => Ok(bulk.fd()),
        }
    }

    pub(crate) fn read(&mut self) -> Option<io::Result<Listed>> {
        match &mut self.0 {
            Source::Entries(entries) => entries.read().map(|entry| {
                entry.map_err(io::Error::from).map(|entry| Listed {
                    name: Name::Entry(entry),
                    stat: None,
                })
            }),
            #[cfg(target_vendor = "apple")]
            Source::Bulk(bulk) => match bulk.next() {
                bulk::Next::Entry(listed) => Some(Ok(listed)),
                bulk::Next::End => None,
                bulk::Next::Failed(error) => Some(Err(error)),
                bulk::Next::FirstReadFailed => match bulk.entries() {
                    Ok(entries) => {
                        self.0 = Source::Entries(entries);
                        self.read()
                    }
                    Err(error) => Some(Err(error)),
                },
            },
        }
    }
}

#[cfg(target_vendor = "apple")]
mod bulk {
    use std::ffi::CStr;
    use std::io;
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};

    use rustix::fs::{Dir, SeekFrom, seek};

    use super::{Listed, Name};
    use crate::scan::{RawStat, S_IFLNK, S_IFREG, reported};

    /// `ATTR_CMN_ERROR` of `<sys/attr.h>`, which the `libc` crate does not define.
    const ATTR_CMN_ERROR: u32 = 0x2000_0000;

    const COMMON: u32 =
        libc::ATTR_CMN_RETURNED_ATTRS | ATTR_CMN_ERROR | libc::ATTR_CMN_NAME | COMMON_STAT;
    const COMMON_STAT: u32 = libc::ATTR_CMN_DEVID
        | libc::ATTR_CMN_OBJTYPE
        | libc::ATTR_CMN_MODTIME
        | libc::ATTR_CMN_OWNERID
        | libc::ATTR_CMN_GRPID
        | libc::ATTR_CMN_ACCESSMASK
        | libc::ATTR_CMN_FLAGS
        | libc::ATTR_CMN_FILEID;
    const FILE: u32 =
        libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_ALLOCSIZE | libc::ATTR_FILE_DATALENGTH;

    /// The object types of `enum vtype` in `<sys/vnode.h>` whose attributes equal those of
    /// `stat`. The other types get an `fstatat`. A directory is one of them, because it is listed
    /// with its own attributes where `fstatat` reports those of what is on top of it: the root of
    /// a mounted filesystem or the target of a firmlink.
    const VREG: u32 = 1;
    const VLNK: u32 = 5;

    /// The flag in `<sys/stat.h>` of an entry in a data vault. Such an entry gets an `fstatat`,
    /// which fails, so it is reported with a read error, as when the directory is read with
    /// `readdir`.
    const UF_DATAVAULT: u32 = 0x0000_0080;

    const PERMISSIONS: u32 = 0o7777;

    const FIRST_SIZE: usize = 2048;
    const NEXT_SIZE: usize = 32 * 1024;

    pub(super) struct Bulk {
        fd: OwnedFd,
        buffer: Vec<u8>,
        offset: usize,
        unread: usize,
        reads: Reads,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Reads {
        None,
        Some,
        Finished,
    }

    pub(super) enum Next {
        Entry(Listed),
        End,
        Failed(io::Error),
        FirstReadFailed,
    }

    impl Bulk {
        pub(super) fn new(fd: OwnedFd) -> Self {
            Self {
                fd,
                buffer: Vec::new(),
                offset: 0,
                unread: 0,
                reads: Reads::None,
            }
        }

        pub(super) fn fd(&self) -> BorrowedFd<'_> {
            self.fd.as_fd()
        }

        pub(super) fn entries(&self) -> io::Result<Dir> {
            let fd = self.fd.try_clone()?;
            seek(&fd, SeekFrom::Start(0))?;
            Ok(Dir::new(fd)?)
        }

        pub(super) fn next(&mut self) -> Next {
            if self.unread == 0 {
                let size = match self.reads {
                    Reads::None => FIRST_SIZE,
                    Reads::Some => NEXT_SIZE,
                    Reads::Finished => return Next::End,
                };
                if self.buffer.len() != size {
                    self.buffer = vec![0; size];
                }
                match self.fill() {
                    Ok(0) => {
                        self.reads = Reads::Finished;
                        self.buffer = Vec::new();
                        return Next::End;
                    }
                    Ok(count) => {
                        self.reads = Reads::Some;
                        self.offset = 0;
                        self.unread = count;
                    }
                    Err(error) => {
                        let first = self.reads == Reads::None;
                        self.reads = Reads::Finished;
                        self.buffer = Vec::new();
                        return if first {
                            Next::FirstReadFailed
                        } else {
                            Next::Failed(error)
                        };
                    }
                }
            }
            let rest = self.buffer.get(self.offset..).unwrap_or_default();
            let length = usize::try_from(Fields::new(rest).u32()).unwrap_or(usize::MAX);
            let Some(listed) = rest.get(..length).and_then(parse) else {
                return self.malformed();
            };
            self.offset += length;
            self.unread -= 1;
            Next::Entry(listed)
        }

        fn malformed(&mut self) -> Next {
            self.reads = Reads::Finished;
            self.unread = 0;
            Next::Failed(io::Error::from(io::ErrorKind::InvalidData))
        }

        #[expect(unsafe_code, reason = "getattrlistbulk is a foreign function")]
        fn fill(&mut self) -> io::Result<usize> {
            let mut attributes = libc::attrlist {
                bitmapcount: libc::ATTR_BIT_MAP_COUNT,
                reserved: 0,
                commonattr: COMMON,
                volattr: 0,
                dirattr: 0,
                fileattr: FILE,
                forkattr: 0,
            };
            loop {
                // SAFETY: `fd` is open, `attributes` is an initialized `attrlist` that outlives
                // the call, and the kernel writes at most `buffer.len()` bytes to `buffer`, which
                // are all initialized.
                let count = unsafe {
                    libc::getattrlistbulk(
                        self.fd.as_raw_fd(),
                        (&raw mut attributes).cast(),
                        self.buffer.as_mut_ptr().cast(),
                        self.buffer.len(),
                        0,
                    )
                };
                if let Ok(count) = usize::try_from(count) {
                    return Ok(count);
                }
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }

    /// The fields of an entry that are not read yet. They are aligned to 4 bytes only.
    struct Fields<'a> {
        rest: &'a [u8],
        truncated: bool,
    }

    impl<'a> Fields<'a> {
        fn new(entry: &'a [u8]) -> Self {
            Self {
                rest: entry,
                truncated: false,
            }
        }

        fn bytes<const N: usize>(&mut self) -> [u8; N] {
            if let Some((field, rest)) = self.rest.split_first_chunk::<N>() {
                self.rest = rest;
                *field
            } else {
                self.rest = &[];
                self.truncated = true;
                [0; N]
            }
        }

        fn u32(&mut self) -> u32 {
            u32::from_ne_bytes(self.bytes())
        }

        fn u64(&mut self) -> u64 {
            u64::from_ne_bytes(self.bytes())
        }

        fn u32_if(&mut self, returned: bool) -> Option<u32> {
            returned.then(|| self.u32())
        }

        fn u64_if(&mut self, returned: bool) -> Option<u64> {
            returned.then(|| self.u64())
        }
    }

    /// The fields follow in the order of their bits, after the error, as `getattrlistbulk(2)`
    /// describes.
    fn parse(entry: &[u8]) -> Option<Listed> {
        let mut fields = Fields::new(entry);
        let _length = fields.u32();
        let common = fields.u32();
        let _volume = fields.u32();
        let _directory = fields.u32();
        let file = fields.u32();
        let _fork = fields.u32();
        let has = |group: u32, attribute: u32| group & attribute != 0;

        let error = fields.u32_if(has(common, ATTR_CMN_ERROR));
        if !has(common, libc::ATTR_CMN_NAME) {
            return None;
        }
        // The offset of the name counts from its own field.
        let name_field = fields.rest;
        let name_offset = usize::try_from(fields.u32()).ok()?;
        let _name_length = fields.u32();
        let name = CStr::from_bytes_until_nul(name_field.get(name_offset..)?).ok()?;

        let device = fields.u32_if(has(common, libc::ATTR_CMN_DEVID));
        let object_type = fields.u32_if(has(common, libc::ATTR_CMN_OBJTYPE));
        let mtime = fields.u64_if(has(common, libc::ATTR_CMN_MODTIME));
        let _mtime_nanoseconds = fields.u64_if(has(common, libc::ATTR_CMN_MODTIME));
        let uid = fields.u32_if(has(common, libc::ATTR_CMN_OWNERID));
        let gid = fields.u32_if(has(common, libc::ATTR_CMN_GRPID));
        let permissions = fields.u32_if(has(common, libc::ATTR_CMN_ACCESSMASK));
        let flags = fields.u32_if(has(common, libc::ATTR_CMN_FLAGS));
        let inode = fields.u64_if(has(common, libc::ATTR_CMN_FILEID));

        let file_type = match object_type {
            Some(VREG) => Some(S_IFREG),
            Some(VLNK) => Some(S_IFLNK),
            Some(_) | None => None,
        };
        let link_count = fields.u32_if(file_type.is_some() && has(file, libc::ATTR_FILE_LINKCOUNT));
        let allocated = fields.u64_if(file_type.is_some() && has(file, libc::ATTR_FILE_ALLOCSIZE));
        let size = fields.u64_if(file_type.is_some() && has(file, libc::ATTR_FILE_DATALENGTH));
        if fields.truncated {
            return None;
        }

        let stat = if error.unwrap_or(0) == 0
            && let Some(file_type) = file_type
            && let Some(device) = device
            && let Some(mtime) = mtime
            && let Some(uid) = uid
            && let Some(gid) = gid
            && let Some(permissions) = permissions
            && let Some(flags) = flags
            && flags & UF_DATAVAULT == 0
            && let Some(inode) = inode
            && let Some(link_count) = link_count
            && let Some(allocated) = allocated
            && let Some(size) = size
        {
            Some(reported(&RawStat {
                mode: file_type | u64::from(permissions & PERMISSIONS),
                link_count: link_count.into(),
                blocks: non_negative(allocated).div_ceil(512),
                size: non_negative(size),
                device: device.into(),
                inode,
                mtime: non_negative(mtime),
                uid,
                gid,
            }))
        } else {
            None
        };
        Some(Listed {
            name: Name::Owned(name.to_owned()),
            stat,
        })
    }

    fn non_negative(bits: u64) -> u64 {
        u64::try_from(bits.cast_signed()).unwrap_or(0)
    }

    #[cfg(test)]
    mod tests {
        use std::ffi::CString;
        use std::fs::File;
        use std::io;
        use std::os::fd::OwnedFd;

        use super::{Bulk, COMMON, FILE, Next, Reads, UF_DATAVAULT, VREG, parse};

        const NAME: &[u8] = b"file\0\0\0\0";

        /// The offset of the name field: after the length, the five attribute groups, and the
        /// error.
        const NAME_FIELD: usize = 28;

        /// An entry of a regular file, laid out as `getattrlistbulk` returns it.
        fn entry(error: u32, flags: u32) -> Vec<u8> {
            let mut fields = Vec::new();
            // The device and the object type.
            for field in [1_u32, VREG] {
                fields.extend(field.to_ne_bytes());
            }
            // The seconds and the nanoseconds of the modification time.
            for field in [1_700_000_000_u64, 0] {
                fields.extend(field.to_ne_bytes());
            }
            // The owner, the group, the permissions, and the flags.
            for field in [501_u32, 20, 0o644, flags] {
                fields.extend(field.to_ne_bytes());
            }
            // The inode, the link count, the allocated size, and the apparent size.
            fields.extend(2_u64.to_ne_bytes());
            fields.extend(1_u32.to_ne_bytes());
            for field in [4096_u64, 10] {
                fields.extend(field.to_ne_bytes());
            }
            let size = |length: usize| u32::try_from(length).unwrap_or(u32::MAX);
            let name_offset = size(8 + fields.len());
            let length = size(NAME_FIELD + 8 + fields.len() + NAME.len());
            let mut entry = Vec::new();
            // The name length counts the terminating zero byte.
            for field in [length, COMMON, 0, 0, FILE, 0, error, name_offset, 5] {
                entry.extend(field.to_ne_bytes());
            }
            entry.extend(fields);
            entry.extend(NAME);
            entry
        }

        fn set(entry: &mut [u8], offset: usize, value: u32) {
            entry[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
        }

        /// The name and the apparent size and the blocks of a parsed entry.
        fn parsed(entry: &[u8]) -> Option<(CString, Option<(u64, u64)>)> {
            parse(entry).map(|listed| {
                let stat = listed.stat.map(|(stat, _)| (stat.size, stat.blocks));
                (listed.name().to_owned(), stat)
            })
        }

        #[test]
        fn parse_entry() {
            assert_eq!(parsed(&entry(0, 0)), Some((c"file".into(), Some((10, 8)))));
            assert_eq!(parsed(&entry(1, 0)), Some((c"file".into(), None)));
            assert_eq!(
                parsed(&entry(0, UF_DATAVAULT)),
                Some((c"file".into(), None))
            );
        }

        #[test]
        fn parse_malformed() {
            let mut without_name = entry(0, 0);
            set(&mut without_name, 4, COMMON & !libc::ATTR_CMN_NAME);
            assert_eq!(parsed(&without_name), None);

            let mut name_outside = entry(0, 0);
            set(&mut name_outside, NAME_FIELD, u32::MAX);
            assert_eq!(parsed(&name_outside), None);

            let unterminated = entry(0, 0);
            assert_eq!(parsed(&unterminated[..unterminated.len() - 4]), None);

            // A name offset of 0 points at its own zero bytes: an empty name, so the name does not
            // need to be in the entry. Cutting the name and one more byte truncates the apparent
            // size, the last field.
            let mut truncated = entry(0, 0);
            set(&mut truncated, NAME_FIELD, 0);
            assert_eq!(parsed(&truncated), Some((c"".into(), Some((10, 8)))));
            assert_eq!(parsed(&truncated[..truncated.len() - NAME.len() - 1]), None);
        }

        #[test]
        fn next_malformed() {
            let valid = entry(0, 0);
            for length in [0, valid.len() + 1] {
                let mut entry = valid.clone();
                set(&mut entry, 0, u32::try_from(length).unwrap_or(u32::MAX));
                let mut bulk =
                    Bulk::new(OwnedFd::from(File::open(".").expect("directory is opened")));
                bulk.buffer = entry;
                bulk.unread = 1;
                bulk.reads = Reads::Some;
                let first = match bulk.next() {
                    Next::Failed(error) => Some(error.kind()),
                    Next::Entry(_) | Next::End | Next::FirstReadFailed => None,
                };
                assert_eq!(first, Some(io::ErrorKind::InvalidData), "{length}");
                let ended = match bulk.next() {
                    Next::End => true,
                    Next::Entry(_) | Next::Failed(_) | Next::FirstReadFailed => false,
                };
                assert!(ended, "{length}");
            }
        }
    }
}
