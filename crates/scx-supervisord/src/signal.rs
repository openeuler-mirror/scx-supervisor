// SPDX-License-Identifier: MulanPSL-2.0

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub fn setup_shutdown_signal() -> Result<Arc<AtomicBool>, std::io::Error> {
    let shutdown = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&shutdown))?;
    signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&shutdown))?;
    Ok(shutdown)
}
