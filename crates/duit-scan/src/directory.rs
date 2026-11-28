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
        #[cfg(target_vendor = "apple")]
        if let Source::Bulk(bulk) = &mut self.0 {
            match bulk.next() {
                bulk::Next::Entry(listed) => return Some(Ok(listed)),
                bulk::Next::End => return None,
                bulk::Next::Failed(error) => return Some(Err(error)),
                bulk::Next::FirstReadFailed => match bulk.entries() {
                    Ok(entries) => self.0 = Source::Entries(entries),
                    Err(error) => return Some(Err(error)),
                },
            }
        }
        match &mut self.0 {
            Source::Entries(entries) => entries.read().map(|entry| {
                entry.map_err(io::Error::from).map(|entry| Listed {
                    name: Name::Entry(entry),
                    stat: None,
                })
            }),
            #[cfg(target_vendor = "apple")]
            Source::Bulk(_) => None,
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
    use crate::scan::{RawStat, reported};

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

    const UF_DATAVAULT: u32 = 0x0000_0080;

    const S_IFREG: u32 = 0o100_000;
    const S_IFLNK: u32 = 0o120_000;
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
                mode: (file_type | (permissions & PERMISSIONS)).into(),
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
}
