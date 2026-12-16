//! Connection options the app can change at runtime (from its settings page).
use std::sync::atomic::{AtomicU32, Ordering};

static PERSIST_HOURS: AtomicU32 = AtomicU32::new(4);
static CONNECT_TIMEOUT: AtomicU32 = AtomicU32::new(8);
static SSHFS_CACHE: AtomicU32 = AtomicU32::new(5);

/// Sets how long idle connections stay open (hours), the connect timeout (seconds) and
/// the sshfs listing cache (seconds). Values are clamped to sane limits.
pub fn set_options(persist_hours: u32, connect_timeout_secs: u32, sshfs_cache_seconds: u32) {
    PERSIST_HOURS.store(persist_hours.clamp(1, 24), Ordering::Relaxed);
    CONNECT_TIMEOUT.store(connect_timeout_secs.clamp(3, 60), Ordering::Relaxed);
    SSHFS_CACHE.store(sshfs_cache_seconds.min(60), Ordering::Relaxed);
}

pub fn persist_hours() -> u32 {
    PERSIST_HOURS.load(Ordering::Relaxed)
}

pub fn connect_timeout_secs() -> u32 {
    CONNECT_TIMEOUT.load(Ordering::Relaxed)
}

pub fn sshfs_cache_seconds() -> u32 {
    SSHFS_CACHE.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_clamped() {
        // Only checks the clamping; other tests do not depend on these values.
        set_options(0, 1, 999);
        assert_eq!(
            (
                persist_hours(),
                connect_timeout_secs(),
                sshfs_cache_seconds()
            ),
            (1, 3, 60)
        );
        set_options(4, 8, 5);
        assert_eq!(
            (
                persist_hours(),
                connect_timeout_secs(),
                sshfs_cache_seconds()
            ),
            (4, 8, 5)
        );
    }
}
