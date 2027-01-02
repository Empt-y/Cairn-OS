//! Keyboards on USB, without the hardware: what they say, what devices say about themselves, and what a controller
//! is told. All of it is plain functions over plain data, so it is tested on any computer. The
//! driver in `apps/keyboard` does the rest.
//!
//! Whatever comes from a device may be wrong or made to do harm, so nothing in here trusts it.
#![no_std]

pub mod describe;
pub mod keys;
pub mod xhci;
