//! Source locations for `strace -k` frames.
//!
//! A frame prints `module(symbol+0xoffset) [0xaddress]`. The address is
//! relocated, so it cannot be fed to addr2line directly; but the module's own
//! symbol table knows where `symbol` lives, so `symbol address + offset` is
//! the unrelocated address addr2line wants.

use object::{Object, ObjectSection, ObjectSegment};

use super::*;

/// A resolved source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Location {
    pub file: String,
    pub line: u32,
}

/// Cache key: module and printed address.
pub(super) type FrameKey = (String, u64);

/// Resolves one frame, reading the module from disk. Returns `None` when the
/// module is missing or has no DWARF line info.
///
/// strace prints the address as an offset into the module file, so it is first
/// mapped back to a virtual address through the ELF load segments.
pub(super) fn resolve(module: &str, file_offset: u64) -> Option<Location> {
    let data = std::fs::read(module).ok()?;
    let object = object::File::parse(&*data).ok()?;
    let probe = virtual_address(&object, file_offset)?;
    let endian = if object.is_little_endian() {
        gimli::RunTimeEndian::Little
    } else {
        gimli::RunTimeEndian::Big
    };
    let dwarf = gimli::Dwarf::load(|id| -> Result<_, gimli::Error> {
        let data = object
            .section_by_name(id.name())
            .and_then(|section| section.data().ok())
            .unwrap_or(&[]);
        Ok(gimli::EndianSlice::new(data, endian))
    })
    .ok()?;
    let context = addr2line::Context::from_dwarf(dwarf).ok()?;
    let mut frames = context.find_frames(probe).skip_all_loads().ok()?;
    while let Some(frame) = frames.next().ok()? {
        if let Some(location) = frame.location {
            return Some(Location {
                file: location.file.unwrap_or("?").to_owned(),
                line: location.line.unwrap_or(0),
            });
        }
    }
    None
}

/// Maps the address strace prints back to a virtual address.
///
/// strace reports `ip - (map_start - map_offset)`, i.e. the address as if the
/// segment were mapped at its file offset. Inverting that per segment and
/// keeping the candidate that lands inside the segment's memory range gives
/// the virtual address; executable segments win when ranges overlap.
fn virtual_address(object: &object::File<'_>, address: u64) -> Option<u64> {
    let mut fallback = None;
    for segment in object.segments() {
        let (file_start, _) = segment.file_range();
        let Some(delta) = segment.address().checked_sub(file_start) else {
            continue;
        };
        let candidate = address.checked_add(delta)?;
        let start = segment.address();
        let end = start.saturating_add(segment.size());
        if candidate < start || candidate >= end {
            continue;
        }
        if segment.permissions().executable() {
            return Some(candidate);
        }
        fallback = Some(candidate);
    }
    // No segment covers it (some modules have none): assume a virtual address.
    fallback.or(Some(address))
}

impl SyslumenApp {
    /// Resolves one frame, caching both hits and misses: opening the module
    /// file is far more expensive than a hash lookup.
    pub(super) fn resolve_frame(&mut self, module: &str, address: u64) -> Option<Location> {
        let key = (module.to_owned(), address);
        if let Some(cached) = self.caches.symbol_cache.get(&key) {
            return cached.clone();
        }
        let resolved = resolve(module, address);
        self.caches.symbol_cache.insert(key, resolved.clone());
        resolved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_module_resolves_to_nothing() {
        assert_eq!(resolve("/nonexistent/module.so", 0x10), None);
    }

    #[test]
    fn addresses_outside_a_module_do_not_resolve() {
        let Some(module) = ["/usr/lib/libc.so.6", "/lib/x86_64-linux-gnu/libc.so.6"]
            .into_iter()
            .find(|path| std::path::Path::new(path).exists())
        else {
            return;
        };
        assert_eq!(resolve(module, u64::MAX), None);
    }

    #[test]
    fn maps_strace_style_offsets_back() {
        let Ok(data) = std::fs::read("target/debug/syslumen") else {
            return;
        };
        let object = object::File::parse(&*data).unwrap();
        let mut checked = 0;
        for segment in object.segments() {
            let (file_start, size) = segment.file_range();
            if size == 0 || !segment.permissions().executable() {
                continue;
            }
            let address = segment.address() + size / 2;
            // What strace prints for this instruction.
            let printed = address - (segment.address() - file_start);
            assert_eq!(virtual_address(&object, printed), Some(address));
            checked += 1;
        }
        assert!(checked > 0, "no executable segment found");
    }
}
