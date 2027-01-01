//! A password while it is typed: memory of its own that is never swapped, dumped, printed or copied.

use std::io::{self, Write};
use std::ptr::NonNull;
use std::sync::atomic::{Ordering, compiler_fence};

/// The most polkit's helper reads as one answer, without the line's end.
pub const MOST_BYTES: usize = 511;

pub struct Secret {
    page: NonNull<u8>,
    size: usize,
    len: usize,
}

// SAFETY: the page belongs to this value alone, and is only reached through it.
unsafe impl Send for Secret {}

impl Secret {
    /// Fails when the system can't keep the page out of swap. Then no password is taken at all.
    pub fn new() -> io::Result<Self> {
        // SAFETY: asks for one number.
        let size = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
        // SAFETY: a new private mapping, with no address asked for.
        let page = unsafe {
            libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0)
        };
        if page == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let secret = Self { page: NonNull::new(page.cast()).ok_or(io::ErrorKind::OutOfMemory)?, size, len: 0 };
        // SAFETY: the page was just mapped, with this size.
        let kept_in = unsafe {
            libc::mlock(page, size) == 0
                && libc::madvise(page, size, libc::MADV_DONTDUMP) == 0
                && libc::madvise(page, size, libc::MADV_DONTFORK) == 0
        };
        // Taken before `secret` is dropped, which makes calls of its own.
        let why = io::Error::last_os_error();
        if kept_in { Ok(secret) } else { Err(why) }
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: `len` is at most MOST_BYTES, which a page holds, and the mapping started out as zeros.
        unsafe { std::slice::from_raw_parts(self.page.as_ptr(), self.len) }
    }

    /// False when it is full.
    pub fn push(&mut self, letter: char) -> bool {
        if self.len + letter.len_utf8() > MOST_BYTES {
            return false;
        }
        // SAFETY: the bytes after `len` are inside the page, as checked above.
        let free = unsafe { std::slice::from_raw_parts_mut(self.page.as_ptr().add(self.len), letter.len_utf8()) };
        self.len += letter.encode_utf8(free).len();
        true
    }

    /// Takes the last letter back. False when there is none.
    pub fn pop(&mut self) -> bool {
        let Some(start) = self.bytes().iter().rposition(|byte| byte & 0xC0 != 0x80) else { return false };
        self.wipe(start);
        true
    }

    pub fn clear(&mut self) {
        self.wipe(0);
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many letters there are.
    pub fn letters(&self) -> usize {
        self.bytes().iter().filter(|byte| *byte & 0xC0 != 0x80).count()
    }

    /// Writes it as one line, straight from its page, and wipes it.
    pub fn hand_over(mut self, to: &mut dyn Write) -> io::Result<()> {
        // SAFETY: a page has room for MOST_BYTES and the line's end.
        let line = unsafe {
            self.page.as_ptr().add(self.len).write(b'\n');
            std::slice::from_raw_parts(self.page.as_ptr(), self.len + 1)
        };
        let sent = to.write_all(line).and_then(|()| to.flush());
        self.len += 1;
        self.clear();
        sent
    }

    fn wipe(&mut self, from: usize) {
        for at in from..self.len {
            // SAFETY: inside the page. Volatile, so that it isn't left out as a write nobody reads.
            unsafe { self.page.as_ptr().add(at).write_volatile(0) };
        }
        compiler_fence(Ordering::SeqCst);
        self.len = from;
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
        // SAFETY: this mapping is ours, and nothing reaches it after this.
        unsafe { libc::munmap(self.page.as_ptr().cast(), self.size) };
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret")
    }
}

#[cfg(test)]
#[path = "tests/secret.rs"]
mod tests;
