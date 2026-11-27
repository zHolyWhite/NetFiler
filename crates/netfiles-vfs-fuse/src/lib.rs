#[cfg(target_os = "linux")]
mod attr;
#[cfg(target_os = "linux")]
mod errno;
#[cfg(target_os = "linux")]
mod filesystem;
#[cfg(target_os = "linux")]
mod mount;
#[cfg(target_os = "linux")]
mod open_dirs;

#[cfg(target_os = "linux")]
pub use mount::mount_until_unmounted;
