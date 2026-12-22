//! How much room is left where the vault is, so keeping sound never fills
//! the disk.

use std::path::Path;

/// Bytes this account can still write on the volume holding `path`, or
/// `None` when the system will not say.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn free_space(path: &Path) -> Option<u64> {
	use std::os::unix::ffi::OsStrExt;

	let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
	let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
	// SAFETY: a valid C string and a buffer of the size the call fills.
	if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
		return None;
	}
	// SAFETY: the call succeeded, so it filled the buffer.
	let stats = unsafe { stats.assume_init() };
	// The field widths differ between the two systems.
	#[allow(clippy::useless_conversion)]
	Some(u64::from(stats.f_bavail).saturating_mul(u64::from(stats.f_frsize)))
}

/// Bytes this account can still write on the volume holding `path`, or
/// `None` when the system will not say.
#[cfg(windows)]
pub fn free_space(path: &Path) -> Option<u64> {
	use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
	use windows::core::HSTRING;

	let mut free = 0;
	// SAFETY: a valid wide string and an out-pointer that lives through the
	// call.
	unsafe {
		GetDiskFreeSpaceExW(
			&HSTRING::from(path.as_os_str()),
			Some(&raw mut free),
			None,
			None,
		)
	}
	.ok()?;
	Some(free)
}

/// Not known here.
#[cfg(not(capture))]
pub fn free_space(_: &Path) -> Option<u64> {
	None
}

#[cfg(all(test, capture))]
mod tests {
	use super::*;

	#[test]
	fn the_temporary_directory_has_room() {
		assert!(free_space(&std::env::temp_dir()).is_some_and(|free| free > 0));
		assert_eq!(free_space(Path::new("/no/such/place")), None);
	}
}
