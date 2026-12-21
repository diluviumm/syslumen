//! Coarse syscall families, shared by the timeline legend, the colours and
//! the filter language.

/// A coarse family a syscall belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// read, write and their vectored variants.
    Io,
    /// open, close, stat and directory listings.
    File,
    /// mmap, munmap, mprotect and friends.
    Memory,
    /// fork/clone/exec/exit/wait.
    Process,
    /// futex, signal masks and sleeps.
    Sync,
    /// sockets and the calls on them.
    Network,
    /// Anything not classified above.
    Other,
}

impl Category {
    /// The short lowercase name, as the filter language takes it
    /// (`cat:network`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Io => "io",
            Self::File => "file",
            Self::Memory => "memory",
            Self::Process => "process",
            Self::Sync => "sync",
            Self::Network => "network",
            Self::Other => "other",
        }
    }

    /// The label the timeline legend shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Io => "I/O",
            Self::File => "file",
            Self::Memory => "memory",
            Self::Process => "process",
            Self::Sync => "sync",
            Self::Network => "network",
            Self::Other => "other",
        }
    }
}

/// The category of a syscall name; unknown names are [`Category::Other`].
pub fn of(name: &str) -> Category {
    match name {
        "read" | "write" | "pread64" | "pwrite64" | "readv" | "writev" => Category::Io,
        "openat" | "open" | "close" | "stat" | "fstat" | "newfstatat" | "statx" | "access"
        | "lseek" | "getdents64" => Category::File,
        "mmap" | "mprotect" | "munmap" | "brk" | "mremap" => Category::Memory,
        "clone" | "clone3" | "execve" | "exit" | "exit_group" | "wait4" => Category::Process,
        "futex" | "rt_sigprocmask" | "rt_sigaction" | "nanosleep" | "clock_nanosleep" => {
            Category::Sync
        }
        "socket" | "connect" | "accept" | "accept4" | "sendto" | "recvfrom" | "bind" | "listen" => {
            Category::Network
        }
        _ => Category::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_syscalls_land_in_their_family() {
        assert_eq!(of("read"), Category::Io);
        assert_eq!(of("openat"), Category::File);
        assert_eq!(of("mmap"), Category::Memory);
        assert_eq!(of("execve"), Category::Process);
        assert_eq!(of("futex"), Category::Sync);
        assert_eq!(of("socket"), Category::Network);
        assert_eq!(of("something_else"), Category::Other);
        assert_eq!(Category::Network.as_str(), "network");
        assert_eq!(Category::Io.label(), "I/O");
    }
}
