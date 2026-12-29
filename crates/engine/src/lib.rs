//! A deterministic discrete-event simulator for software architectures.
//!
//! The same design, settings and seed give the same result, bit for bit, on
//! every platform. Time is kept in whole nanoseconds, and every logarithm,
//! cosine and power comes from the `libm` crate, because the standard
//! library's versions may differ between platforms and Rust releases.

pub mod api;
pub mod model;
pub mod report;
pub mod rng;
mod sim;

pub use model::{Design, RunConfig};
pub use report::{simulate_many, RunResult, Study};
pub use sim::{simulate, trace};
