//! Small helpers around `std::sync`.

use std::sync::{Mutex, MutexGuard};

/// Locks a mutex.
///
/// A lock is only poisoned when a thread panicked while holding it. With `panic = "abort"`
/// that ends the whole app first, so in practice this only matters in tests, where the data
/// is still usable and is taken as is.
///
/// * `mutex` - the mutex to lock.
///
/// Returns the guard.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
